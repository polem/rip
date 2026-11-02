import AVFAudio
import Observation
#if os(iOS)
import UIKit
#endif

/// The side being recorded or waited for, kept across screens: only Stop ends it.
@MainActor @Observable final class Recorder {
    private let library: Library
    /// The album the record screen is open for, or whose side is recorded.
    private(set) var album: String?
    private(set) var inputs: [InputChoice] = []
    private(set) var input: String?
    private(set) var pairs: [String] = []
    /// The chosen input's, which its pairs are named after.
    private var channels: (count: Int, names: [String]) = (0, [])
    private(set) var pair = 0
    /// The input is open: armed, listened to, or recording.
    private(set) var recording = false
    private(set) var busy = false
    private(set) var status: Status?
    /// The input is open only to be listened to and metered: Record starts its take.
    private(set) var listening = false
    /// The side being recorded, and its peaks as of `drawn` frames.
    private(set) var side: UInt32 = 0
    private(set) var peaks: [Float] = []
    private(set) var drawn: UInt64 = 0
    /// Counts the sides stopped, for the record screen to close.
    private(set) var stops = 0
    /// The record screen is showing, which the banner then leaves to it.
    var onScreen = false
    /// The audio file being imported as the side, instead of the input.
    private(set) var importing: Import?
    /// The picked file, readable until its import stops.
    private var scoped: URL?
    private var classifier: MusicClassifier?
    private var polling: Task<Void, Never>?

    init(library: Library) {
        self.library = library
        #if os(iOS)
        let center = NotificationCenter.default
        center.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: .main) { [weak self] note in
            let began = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt == AVAudioSession.InterruptionType.began.rawValue
            MainActor.assumeIsolated { self?.interrupted(began: began) }
        }
        center.addObserver(forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main) { [weak self] note in
            let reason = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt
            let before = note.userInfo?[AVAudioSessionRouteChangePreviousRouteKey] as? AVAudioSessionRouteDescription
            let unavailable = reason == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue ? before?.inputs.first?.uid : nil
            MainActor.assumeIsolated { self?.routeChanged(unavailable: unavailable) }
        }
        #endif
    }

    /// Armed: nothing is taken yet.
    var waiting: Bool { recording && status?.armed == true }

    /// A take is being written: the input, pair and auto-start stay as they are until it stops.
    var taking: Bool { recording && !waiting }

    var choice: InputChoice? { inputs.first { $0.id == input } }

    /// The input last chosen, opened again when present.
    private static let inputKey = "input"

    /// Each interface's pair last recorded, by its name: those chosen under the Audio 6's former names are dropped.
    private static func pairKey(_ input: InputChoice) -> String { "inputPair.\(input.name)" }

    /// The record screen of `album` opened: its input opens, unless a recording is already open.
    func show(_ album: String) {
        onScreen = true
        guard !recording, !busy else { return }
        self.album = album
        inputs = library.run { try AudioSession.inputs(library.ripper) } ?? []
        if let remembered = UserDefaults.standard.string(forKey: Self.inputKey), inputs.contains(where: { $0.id == remembered }) {
            input = remembered
            choosePair()
        }
        open()
    }

    /// The record screen closed: an input only listened to closes with it, an armed one keeps waiting for the record.
    func leave() {
        onScreen = false
        guard !busy else { return }
        if listening, waiting {
            busy = true
            Task {
                await closeArmed()
                library.run { try AudioSession.endCapture() }
                album = nil
                busy = false
            }
        } else if !recording {
            library.run { try AudioSession.endCapture() }
            album = nil
        }
    }

    func choose(input: String?) {
        self.input = input
        UserDefaults.standard.set(input, forKey: Self.inputKey)
        reopen(choosingPair: true)
    }

    func choose(pair: Int) {
        self.pair = pair
        if let choice { UserDefaults.standard.set(pair, forKey: Self.pairKey(choice)) }
        reopen()
    }

    /// Starts the take of an armed or listened input now.
    func begin() {
        library.ripper.begin()
        listening = false
    }

    /// The name the user gave the pair `pair` of `input`.
    private static func pairNameKey(_ input: InputChoice, _ pair: Int) -> String { "pairName.\(input.name).\(pair)" }

    func renamed(pair: Int) -> Bool {
        choice.map { UserDefaults.standard.string(forKey: Self.pairNameKey($0, pair)) != nil } ?? false
    }

    /// Names the chosen input's pair `pair`, back to its own name when `nil`.
    func rename(pair: Int, to name: String?) {
        guard let choice else { return }
        UserDefaults.standard.set(name, forKey: Self.pairNameKey(choice, pair))
        namePairs()
    }

    private func namePairs() {
        guard let choice else { return }
        let renamed = (0..<max(channels.count, 1)).compactMap { pair in
            UserDefaults.standard.string(forKey: Self.pairNameKey(choice, pair)).map { (UInt16(pair), $0) }
        }
        pairs = inputPairs(
            name: choice.name, channels: UInt16(channels.count), channelNames: channels.names,
            renamed: Dictionary(uniqueKeysWithValues: renamed))
    }

    private func choosePair() {
        pairs = []
        pair = 0
        guard let choice else { return }
        do {
            channels = try AudioSession.channels(choice)
        } catch {
            library.error = "\(error)"
            return
        }
        namePairs()
        let remembered = UserDefaults.standard.object(forKey: Self.pairKey(choice)) as? Int
        pair = min(remembered ?? Int(defaultPair(name: choice.name)), pairs.count - 1)
    }

    /// Opens the input: armed with Auto-start, else only listened to with Listen.
    private func open() {
        if library.autoStart {
            start()
        } else if library.listen {
            start(listening: true)
        }
    }

    func start(listening: Bool = false) {
        guard let album else { return }
        busy = true
        Task { [ripper = library.ripper, input, pair, rate = library.sampleRate] in
            defer { busy = false }
            do {
                let device = try await AudioSession.prepare(input, rate: rate)
                (side, peaks, drawn) = (UInt32(library.album(album)?.sides.count ?? 0), [], 0)
                try await Task.detached {
                    try listening ? ripper.listen(album: album, input: device, pair: UInt16(pair)) : ripper.start(album: album, input: device, pair: UInt16(pair))
                }.value
                self.listening = listening
                classifier = MusicClassifier(ripper: ripper) { [library] error in
                    Task { @MainActor in library.notice = "No sound classifier: \(error.localizedDescription)" }
                }
                recording = true
                setIdleTimer(disabled: true)
                polling = Task { await poll(album) }
            } catch {
                library.run { try AudioSession.endCapture() }
                library.error = "\(error)"
            }
        }
    }

    /// Imports the audio file picked as the next side of `album`, as a recorded one: no sound classifier, it would
    /// fall behind a file decoded faster than it plays.
    func importSide(_ picked: Result<URL, any Error>, into album: String) {
        guard !recording, !busy, let url = library.run({ try picked.get() }) else { return }
        busy = true
        let scoped = url.startAccessingSecurityScopedResource() ? url : nil
        Task { [ripper = library.ripper] in
            defer { busy = false }
            do {
                let side = UInt32(library.album(album)?.sides.count ?? 0)
                let path = url.path(percentEncoded: false)
                importing = try await Task.detached { try ripper.importSide(album: album, path: path) }.value
                (self.album, self.side, self.scoped, peaks, drawn) = (album, side, scoped, [], 0)
                if importing?.lossy == true {
                    library.notice = "\(url.lastPathComponent) is MP3 or AAC: the side is not lossless"
                }
                recording = true
                setIdleTimer(disabled: true)
                polling = Task { await poll(album) }
            } catch {
                scoped?.stopAccessingSecurityScopedResource()
                library.error = "\(error)"
            }
        }
    }

    /// The share of the file imported so far, when its length is known.
    var imported: Double? {
        guard let frames = importing?.frames, frames > 0, let status else { return nil }
        return min(Double(status.frames) / Double(frames), 1)
    }

    private func poll(_ album: String) async {
        var drawing = true
        while recording, !Task.isCancelled {
            let status = library.ripper.status()
            self.status = status
            classifier?.feed()
            if drawing, !status.armed, status.frames >= drawn + UInt64(status.rate) {
                if let peaks = library.run({ try library.ripper.overview(album: album, side: side, from: 0, to: status.frames, buckets: 300) }) {
                    (self.peaks, drawn) = (peaks, status.frames)
                } else {
                    drawing = false
                }
            }
            if !status.recording {
                stop(status.stopReason)
                return
            }
            try? await Task.sleep(for: .milliseconds(50))
        }
    }

    /// Opens the input again on the input, pair, listening and auto-start chosen, while nothing was taken yet. Busy
    /// at once: choosing the pair changes it, which must not close the input a second time. The open input is closed
    /// before the pair is chosen, as the session must not change under its stream.
    func reopen(choosingPair: Bool = false) {
        guard !busy, !taking else { return }
        busy = true
        Task {
            if waiting { await closeArmed() }
            if choosingPair { choosePair() }
            busy = false
            open()
        }
    }

    /// Closes the input of an armed recording: it made no side.
    private func closeArmed() async {
        polling?.cancel()
        recording = false
        listening = false
        classifier?.finish()
        classifier = nil
        _ = await library.detached { try $0.disarm() }
        status = nil
    }

    /// Ends the side; a cancelled import's is deleted.
    func stop(_ reason: StopReason? = nil, cancel: Bool = false) {
        guard let album else { return }
        polling?.cancel()
        recording = false
        busy = true
        setIdleTimer(disabled: false)
        classifier?.finish()
        classifier = nil
        Task { [side] in
            await library.changeDetached { ripper in
                let stopped = try ripper.stop()
                return cancel ? try ripper.deleteSide(album: album, side: side) : stopped
            }
            if importing == nil { library.run { try AudioSession.endCapture() } }
            scoped?.stopAccessingSecurityScopedResource()
            (importing, scoped, status) = (nil, nil, nil)
            switch reason {
            case .silence: library.notice = "Stopped after \(library.stopAfterSilence) s of silence"
            case .lockedGroove: library.notice = "Stopped at the run-out groove"
            case .unplugged: library.notice = "Stopped: the input was unplugged"
            case .endOfFile, nil: break
            }
            // The new side is then named and cut after the sleeve's tracklist.
            if library.album(album)?.photos.contains(where: { !$0.lines.isEmpty }) == true {
                Task { [library] in await library.readSleeve(album) }
            }
            self.album = nil
            stops += 1
            busy = false
        }
    }

    #if os(iOS)
    /// A call or Siri stops the input: the take goes on once it ends, the gap kept in its log.
    private func interrupted(began: Bool) {
        guard recording else { return }
        if began {
            library.ripper.note(note: "gap: interrupted")
        } else {
            do {
                try AVAudioSession.sharedInstance().setActive(true)
                library.ripper.note(note: "resumed")
            } catch {
                library.ripper.note(note: "not resumed: \(error)")
                library.error = "The recording could not resume after the interruption: \(error)"
            }
        }
    }

    /// Headphones coming or going leave the interface as the input; the rate and route are logged. The interface
    /// unplugged, the chosen one or the default's, `unavailable`, stops the recording: iOS would go on with the
    /// built-in microphone.
    private func routeChanged(unavailable: String?) {
        guard recording else { return }
        let session = AVAudioSession.sharedInstance()
        if let gone = input ?? unavailable, session.availableInputs?.contains(where: { $0.uid == gone }) != true {
            return library.ripper.unplugged()
        }
        if let input, session.currentRoute.inputs.first?.uid != input,
           let port = session.availableInputs?.first(where: { $0.uid == input }) {
            do {
                try session.setPreferredInput(port)
            } catch {
                library.ripper.note(note: "input not restored: \(error)")
                library.error = "The recording could not go back to \(port.portName): \(error)"
            }
        }
        let route = session.currentRoute
        let names = { (ports: [AVAudioSessionPortDescription]) in ports.map(\.portName).joined(separator: ", ") }
        library.ripper.note(note: "route: from \(names(route.inputs)) to \(names(route.outputs)) at \(Int(session.sampleRate)) Hz")
    }
    #endif

    private func setIdleTimer(disabled: Bool) {
        #if os(iOS)
        UIApplication.shared.isIdleTimerDisabled = disabled
        #endif
    }
}
