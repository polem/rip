import AVFoundation
#if os(macOS)
import AppKit
#endif
import MediaPlayer
import UniformTypeIdentifiers
import Observation
import Synchronization

/// The music player: a queue of songs on an `AVQueuePlayer` holding the current one and the next, gapless as the
/// record played, shown on the lock screen and driven by its controls and the AirPods'.
@MainActor @Observable final class Player {
    enum Repeat { case off, all, one }

    /// In the order they play.
    private(set) var queue: [Song] = []
    private(set) var index: Int?
    private(set) var playing = false
    private(set) var elapsed: Double = 0
    var volume: Float = 1 {
        didSet { player.volume = volume }
    }
    var shuffle = false {
        didSet { reshuffle() }
    }
    var repeatMode = Repeat.off {
        didSet { enqueueNext() }
    }
    /// The queue as chosen, which turning shuffle off goes back to.
    private var chosen: [Song] = []
    private let player = AVQueuePlayer()
    /// Seeks not yet done: the time observed meanwhile is the one left behind.
    private var seeks = 0
    private let library: Library
    private let takes: TakeLoader

    var current: Song? { index.map { queue[$0] } }
    var upcoming: ArraySlice<Song> { index.map { queue[($0 + 1)...] } ?? [] }
    /// The current song's time as it plays, unobserved: for views redrawn every frame.
    var time: Double { seeks == 0 ? player.currentTime().seconds : elapsed }

    init(library: Library) {
        self.library = library
        takes = TakeLoader(ripper: library.ripper)
        player.addPeriodicTimeObserver(forInterval: CMTime(value: 1, timescale: 2), queue: .main) { [weak self] time in
            MainActor.assumeIsolated { if self?.seeks == 0 { self?.elapsed = time.seconds } }
        }
        NotificationCenter.default.addObserver(forName: AVPlayerItem.didPlayToEndTimeNotification, object: nil, queue: .main) { [weak self] note in
            let item = note.object as? AVPlayerItem
            MainActor.assumeIsolated { if let self, (item?.asset as? AVURLAsset)?.url == self.current?.url { self.ended() } }
        }
        #if os(iOS)
        // The player stops by itself when the headphones go, as Apple Music does: shown paused too.
        NotificationCenter.default.addObserver(forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main) { [weak self] note in
            let unavailable = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue
            MainActor.assumeIsolated { if unavailable { self?.pause() } }
        }
        #endif
        let commands = MPRemoteCommandCenter.shared()
        on(commands.playCommand) { player, _ in player.resume() }
        on(commands.pauseCommand) { player, _ in player.pause() }
        on(commands.togglePlayPauseCommand) { player, _ in player.toggle() }
        on(commands.nextTrackCommand) { player, _ in player.next() }
        on(commands.previousTrackCommand) { player, _ in player.previous() }
        on(commands.changePlaybackPositionCommand) { player, event in
            if let event = event as? MPChangePlaybackPositionCommandEvent { player.seek(to: event.positionTime) }
        }
    }

    private func on(_ command: MPRemoteCommand, _ action: @escaping @MainActor (Player, MPRemoteCommandEvent) -> Void) {
        command.addTarget { [weak self] event in
            MainActor.assumeIsolated { if let self { action(self, event) } }
            return .success
        }
    }

    func play(_ songs: [Song], from start: Int = 0, at seconds: Double = 0, shuffled: Bool = false) {
        chosen = songs
        queue = songs
        index = start
        shuffle = shuffled
        load(play: true)
        if seconds > 0 { seek(to: seconds) }
    }

    /// Plays `songs` after the current one, or after the queue: those already in it move there. With nothing to
    /// play, playing them next starts them, queueing them only lines them up.
    func enqueue(_ songs: [Song], next: Bool) {
        guard let current else {
            if next { return play(songs) }
            chosen = songs
            queue = songs
            index = 0
            return load(play: false)
        }
        let songs = songs.filter { $0 != current }
        func place(in list: inout [Song]) {
            list.removeAll { songs.contains($0) }
            list.insert(contentsOf: songs, at: next ? list.firstIndex(of: current)! + 1 : list.endIndex)
        }
        place(in: &queue)
        place(in: &chosen)
        index = queue.firstIndex(of: current)
        enqueueNext()
    }

    func toggle() { playing ? pause() : resume() }

    func resume() {
        guard current != nil, library.run({ try AudioSession.preparePlayer() }) != nil else { return }
        player.play()
        playing = true
        inform()
    }

    func pause() {
        player.pause()
        playing = false
        AudioSession.playing = false
        inform()
    }

    func next() {
        guard let index else { return }
        if index + 1 < queue.count {
            self.index = index + 1
        } else if repeatMode != .off {
            self.index = 0
        } else {
            return
        }
        load(play: playing)
    }

    /// Back to the song's start, or to the song before within its first three seconds.
    func previous() {
        guard let index else { return }
        if elapsed < 3, index > 0 || repeatMode != .off {
            self.index = index > 0 ? index - 1 : queue.count - 1
            load(play: playing)
        } else {
            seek(to: 0)
        }
    }

    func seek(to seconds: Double) {
        elapsed = seconds
        seeks += 1
        player.seek(to: CMTime(seconds: seconds, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero) { [weak self] _ in
            Task { @MainActor in self?.seeks -= 1 }
        }
        MPNowPlayingInfoCenter.default().nowPlayingInfo?[MPNowPlayingInfoPropertyElapsedPlaybackTime] = seconds
    }

    /// Moves songs among the upcoming ones, `offsets` counted from the first of them.
    func move(fromOffsets offsets: IndexSet, toOffset offset: Int) {
        guard let index else { return }
        queue.move(fromOffsets: IndexSet(offsets.map { $0 + index + 1 }), toOffset: offset + index + 1)
        enqueueNext()
    }

    func remove(atOffsets offsets: IndexSet) {
        guard let index else { return }
        let removed = offsets.map { queue[$0 + index + 1] }
        queue.remove(atOffsets: IndexSet(offsets.map { $0 + index + 1 }))
        chosen.removeAll { removed.contains($0) }
        enqueueNext()
    }

    /// Shuffled, the current song stays first and the rest follow in any order; unshuffled, the chosen order comes
    /// back from the current song.
    private func reshuffle() {
        guard let current else { return }
        if shuffle {
            queue = [current] + queue.filter { $0 != current }.shuffled()
            index = 0
        } else {
            queue = chosen
            index = chosen.firstIndex(of: current)
        }
        enqueueNext()
    }

    private func load(play: Bool) {
        guard let current else { return }
        player.removeAllItems()
        player.insert(item(current), after: nil)
        elapsed = 0
        enqueueNext()
        play ? resume() : inform()
    }

    private func item(_ song: Song) -> AVPlayerItem {
        let asset = AVURLAsset(url: song.url)
        if song.url.scheme == TakeLoader.scheme {
            takes.ripper.withLock { $0 = library.ripper }
            asset.resourceLoader.setDelegate(takes, queue: DispatchQueue(label: "dev.rip.take"))
        }
        return AVPlayerItem(asset: asset)
    }

    /// The song after the current one waits behind it, for the player to go on without a gap.
    private func enqueueNext() {
        player.items().dropFirst().forEach(player.remove)
        guard let index, let next = following(index) else { return }
        player.insert(item(queue[next]), after: nil)
    }

    private func following(_ index: Int) -> Int? {
        switch repeatMode {
        case .one: index
        case _ where index + 1 < queue.count: index + 1
        case .all: 0
        case .off: nil
        }
    }

    /// The player went on to the next item by itself, or ran out.
    private func ended() {
        guard let index else { return }
        if let next = following(index) {
            self.index = next
            elapsed = 0
            enqueueNext()
            inform()
        } else {
            self.index = 0
            load(play: false)
            pause()
        }
    }

    /// What the lock screen, Control Center and the AirPods show.
    private func inform() {
        let center = MPNowPlayingInfoCenter.default()
        guard let current else {
            center.nowPlayingInfo = nil
            return
        }
        var info: [String: Any] = [
            MPMediaItemPropertyTitle: current.title,
            MPMediaItemPropertyArtist: current.artist,
            MPMediaItemPropertyAlbumTitle: current.album,
            MPMediaItemPropertyPlaybackDuration: current.duration,
            MPNowPlayingInfoPropertyElapsedPlaybackTime: elapsed,
            MPNowPlayingInfoPropertyPlaybackRate: playing ? 1.0 : 0.0,
        ]
        if let artwork = current.artwork.flatMap(Self.artwork) { info[MPMediaItemPropertyArtwork] = artwork }
        center.nowPlayingInfo = info
        #if os(macOS)
        center.playbackState = playing ? .playing : .paused
        #endif
    }

    /// Made off the main actor: the system asks for the image on a queue of its own.
    private nonisolated static func artwork(_ data: Data) -> MPMediaItemArtwork? {
        guard let image = PlatformImage(data: data) else { return nil }
        return MPMediaItemArtwork(boundsSize: image.size) { _ in image }
    }
}

/// Hands the player a record's track from its take, through the record's sound, as the WAV file the ripper streams:
/// it plays as an exported file does, queued, gapless and on the lock screen.
final class TakeLoader: NSObject, AVAssetResourceLoaderDelegate, Sendable {
    static let scheme = "rip-take"
    /// The library's, which changes with its folders: set as each take is queued.
    let ripper: Mutex<Ripper>

    init(ripper: Ripper) {
        self.ripper = Mutex(ripper)
    }

    static func url(album: String, side: Int, track: Int) -> URL {
        URL(string: "\(scheme)://track/\(album)/\(side)/\(track)")!
    }

    func resourceLoader(_ resourceLoader: AVAssetResourceLoader,
                        shouldWaitForLoadingOfRequestedResource loadingRequest: AVAssetResourceLoadingRequest) -> Bool {
        guard let url = loadingRequest.request.url, case let parts = url.pathComponents.dropFirst(), parts.count == 3,
              let side = UInt32(parts[2]), let track = UInt32(parts[3]) else { return false }
        // Answered on the asset's own delegate queue: the request may not leave it, and the asset's next one waits.
        Self.serve(loadingRequest, ripper.withLock { $0 }, parts[1], side, track)
        return true
    }

    /// Answers until the range asked is handed or the player lets it go.
    private static func serve(_ request: AVAssetResourceLoadingRequest, _ ripper: Ripper,
                              _ album: String, _ side: UInt32, _ track: UInt32) {
        let data = request.dataRequest
        do {
            let wav = try ripper.trackWav(album: album, side: side, track: track, offset: UInt64(data?.requestedOffset ?? 0))
            if let info = request.contentInformationRequest {
                info.contentType = UTType.wav.identifier
                info.contentLength = Int64(wav.length())
                info.isByteRangeAccessSupported = true
            }
            if let data {
                var left = data.requestsAllDataToEndOfResource ? Int.max : data.requestedLength
                while left > 0, !request.isCancelled {
                    let bytes = try wav.read()
                    if bytes.isEmpty { break }
                    data.respond(with: bytes.prefix(left))
                    left -= min(bytes.count, left)
                }
            }
            request.finishLoading()
        } catch {
            request.finishLoading(with: error)
        }
    }
}
