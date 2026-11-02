#if os(iOS)
import BackgroundTasks
#endif
import Foundation
import Observation

/// The albums, kept in step with the ripper's: every change is saved at once.
@MainActor @Observable final class Library {
    private(set) var ripper: Ripper
    /// Where albums and their takes are kept.
    private(set) var recordings: URL
    /// Where tracks are exported.
    private(set) var exports: URL
    private(set) var albums: [Album] = []
    private(set) var discogsConnected = false
    /// The user's Discogs collection, as last fetched.
    private(set) var collection: [Candidate] = []
    private(set) var refreshingCollection = false
    private(set) var acoustidKey: String?
    var searchDiscogs = UserDefaults.standard.object(forKey: "searchDiscogs") as? Bool ?? true {
        didSet {
            UserDefaults.standard.set(searchDiscogs, forKey: "searchDiscogs")
            ripper.setSources(sources: sources)
        }
    }
    var searchMusicBrainz = UserDefaults.standard.object(forKey: "searchMusicBrainz") as? Bool ?? true {
        didSet {
            UserDefaults.standard.set(searchMusicBrainz, forKey: "searchMusicBrainz")
            ripper.setSources(sources: sources)
        }
    }
    /// Title-cases shouted names read off photos and puts their versions in brackets.
    var cleanNames = UserDefaults.standard.object(forKey: "cleanNames") as? Bool ?? true {
        didSet {
            UserDefaults.standard.set(cleanNames, forKey: "cleanNames")
            ripper.setCleanNames(on: cleanNames)
        }
    }
    /// Plays the input in the headphones while recording.
    var listen = UserDefaults.standard.bool(forKey: "listen") {
        didSet {
            UserDefaults.standard.set(listen, forKey: "listen")
            ripper.setMonitor(on: listen)
        }
    }
    /// Seconds of silence after music that end a recording, 0 for never.
    var stopAfterSilence = UserDefaults.standard.object(forKey: "stopAfterSilence") as? Int ?? 20 {
        didSet {
            UserDefaults.standard.set(stopAfterSilence, forKey: "stopAfterSilence")
            ripper.setStopAfterSilence(seconds: UInt32(stopAfterSilence))
        }
    }
    /// Recordings wait for the record to start.
    var autoStart = UserDefaults.standard.bool(forKey: "autoStart") {
        didSet {
            UserDefaults.standard.set(autoStart, forKey: "autoStart")
            ripper.setAutoStart(on: autoStart)
        }
    }
    /// The rate recordings are asked at, 0 for the input's best up to 96 kHz.
    var sampleRate = UserDefaults.standard.object(forKey: "sampleRate") as? Int ?? 48_000 {
        didSet {
            UserDefaults.standard.set(sampleRate, forKey: "sampleRate")
            ripper.setSampleRate(hz: UInt32(sampleRate))
        }
    }
    /// The albums whose photos are being read again.
    private(set) var readingSleeve: Set<String> = []
    /// How far each album being exported is.
    private(set) var exporting: [String: ExportProgress] = [:]
    var error: String?
    /// What to tell the user once a screen closed by itself.
    var notice: String?

    /// On a Mac, `~/Music/Rip`; on iOS, the app's Documents, which the Files app shows.
    nonisolated static let folder: URL = {
        #if os(macOS)
        URL.musicDirectory.appending(path: "Rip")
        #else
        URL.documentsDirectory
        #endif
    }()

    /// A folder the user may choose instead of the app's own, kept as a bookmark.
    enum Folder: String {
        case recordings, exports

        var standard: URL { Library.folder.appending(path: self == .recordings ? "Takes" : "Music") }
    }

    init() {
        let (recordings, exports) = (Self.resolve(.recordings), Self.resolve(.exports))
        (self.recordings, self.exports) = (recordings, exports)
        do {
            ripper = try Self.ripper(recordings, exports)
        } catch {
            // A chosen folder gone bad, on a drive unplugged or full: the app's own keep Rip usable meanwhile.
            let (recordings, exports) = (Folder.recordings.standard, Folder.exports.standard)
            (self.recordings, self.exports) = (recordings, exports)
            ripper = try! Self.ripper(recordings, exports)
            self.error = "\(error): Rip uses its own folders until the chosen ones are readable."
        }
        acoustidKey = Keychain.read("acoustid")
        configure()
        Task { albums = await detached { try $0.albums() } ?? [] }
        loadCollection()
    }

    private static func ripper(_ recordings: URL, _ exports: URL) throws -> Ripper {
        try Ripper(library: recordings.path(percentEncoded: false), music: exports.path(percentEncoded: false), encoder: AudioToolboxEncoder())
    }

    /// Hands the ripper the user's accounts and settings.
    private func configure() {
        if let saved = Keychain.read("discogs")?.split(separator: "\n").map(String.init), saved.count == 2 {
            ripper.setDiscogsToken(token: saved[0], secret: saved[1])
            discogsConnected = true
        }
        ripper.setAcoustidKey(key: acoustidKey)
        ripper.setSources(sources: sources)
        ripper.setCleanNames(on: cleanNames)
        ripper.setMonitor(on: listen)
        ripper.setStopAfterSilence(seconds: UInt32(stopAfterSilence))
        ripper.setSampleRate(hz: UInt32(sampleRate))
        ripper.setAutoStart(on: autoStart)
    }

    /// Where exported tracks are found: the exports folder, and the app's own when another was chosen.
    var musicFolders: [URL] {
        exports == Folder.exports.standard ? [exports] : [exports, Folder.exports.standard]
    }

    func isChosen(_ folder: Folder) -> Bool { UserDefaults.standard.data(forKey: folder.rawValue) != nil }

    /// Keeps `folder` in `url`, the app's own when `nil`: albums recorded before stay where they were.
    func choose(_ url: URL?, for folder: Folder) throws {
        if let url {
            let accessing = url.startAccessingSecurityScopedResource()
            defer { if accessing { url.stopAccessingSecurityScopedResource() } }
            let bookmark = try url.bookmarkData(options: Self.bookmarkCreation, includingResourceValuesForKeys: nil, relativeTo: nil)
            UserDefaults.standard.set(bookmark, forKey: folder.rawValue)
        } else {
            UserDefaults.standard.removeObject(forKey: folder.rawValue)
        }
        let previous = [recordings, exports]
        recordings = Self.resolve(.recordings)
        exports = Self.resolve(.exports)
        previous.forEach { $0.stopAccessingSecurityScopedResource() }
        ripper = try Self.ripper(recordings, exports)
        configure()
        Task { albums = await detached { try $0.albums() } ?? [] }
        loadCollection()
    }

    /// The folder the user chose, accessed until it is changed, else the app's own: so too when it is gone.
    private static func resolve(_ folder: Folder) -> URL {
        var stale = false
        guard let bookmark = UserDefaults.standard.data(forKey: folder.rawValue),
              let url = try? URL(resolvingBookmarkData: bookmark, options: bookmarkResolution, bookmarkDataIsStale: &stale)
        else { return folder.standard }
        _ = url.startAccessingSecurityScopedResource()
        return url
    }

    #if os(macOS)
    private static let bookmarkCreation: URL.BookmarkCreationOptions = .withSecurityScope
    private static let bookmarkResolution: URL.BookmarkResolutionOptions = .withSecurityScope
    #else
    private static let bookmarkCreation: URL.BookmarkCreationOptions = .minimalBookmark
    private static let bookmarkResolution: URL.BookmarkResolutionOptions = []
    #endif

    func album(_ id: String) -> Album? { albums.first { $0.id == id } }

    /// Discogs searches only as a signed-in user.
    var sources: [Source] {
        (searchDiscogs && discogsConnected ? [.discogs] : []) + (searchMusicBrainz ? [.musicBrainz] : [])
    }

    func cover(_ album: Album) -> URL? {
        album.cover.map { file(album, $0) }
    }

    func file(_ album: Album, _ name: String) -> URL {
        recordings.appending(path: album.id).appending(path: name)
    }

    func setDiscogsToken(_ token: DiscogsToken?) throws {
        try Keychain.write("discogs", token.map { "\($0.token)\n\($0.secret)" })
        ripper.setDiscogsToken(token: token?.token, secret: token?.secret)
        discogsConnected = token != nil
        ripper.setSources(sources: sources)
        try ripper.forgetCollection()
        collection = []
        if discogsConnected { Task { await refreshCollection() } }
    }

    /// The collection as last fetched at once, then fetched anew.
    private func loadCollection() {
        guard discogsConnected else { return }
        collection = run { try ripper.collection() } ?? []
        Task { await refreshCollection() }
    }

    func refreshCollection() async {
        refreshingCollection = true
        if let found = await detached({ try $0.refreshCollection() }) { collection = found }
        refreshingCollection = false
    }

    /// The releases of the collection no record was named after.
    var unripped: [Candidate] { discogsConnected ? notRipped(collection: collection, ripped: albums.compactMap(\.discogsId)) : [] }

    func inCollection(_ album: Album) -> Bool { collection.contains { $0.id == album.discogsId } }

    func addToCollection(_ album: Album) async {
        let id = album.id
        if let added = await detached({ try $0.addToCollection(album: id) }) { collection = added }
    }

    /// A new record named after a release of the collection.
    func ripFromCollection(_ release: Candidate) async -> Album? {
        let id = release.id
        guard let album = await detached({ try $0.ripFromCollection(release: id) }) else { return nil }
        albums.insert(album, at: 0)
        return album
    }

    func setAcoustidKey(_ key: String?) throws {
        try Keychain.write("acoustid", key)
        ripper.setAcoustidKey(key: key)
        acoustidKey = key
    }

    func create() -> Album? {
        run {
            let album = try ripper.createAlbum()
            albums.insert(album, at: 0)
            return album
        }
    }

    func delete(_ album: Album) {
        run {
            try ripper.deleteAlbum(id: album.id)
            albums.removeAll { $0.id == album.id }
        }
    }

    /// Reads all the album's photos again, with the on-device language model when there is one, else with the core's
    /// heuristics.
    func readSleeve(_ id: String) async {
        readingSleeve.insert(id)
        do {
            let photos = album(id)?.photos ?? []
            let reading = try await Task.detached { try await modelReading(photos) }.value
            await changeDetached { ripper in
                try reading.map { try ripper.applyReading(album: id, reading: $0) } ?? ripper.applyPhotos(album: id, photos: [])
            }
        } catch {
            self.error = "\(error)"
        }
        readingSleeve.remove(id)
    }

    /// Exports the album past the screen that asked for it, and tells the user once done.
    func export(_ id: String) {
        let ripper = ripper
        exporting[id] = ExportProgress(tracks: [], secondsLeft: nil)
        #if os(iOS)
        if #available(iOS 26, *) {
            let title = album(id)?.title ?? ""
            // The system kills the app on a second registration of an identifier, so each export gets its own.
            let identifier = "\(Bundle.main.bundleIdentifier!).export.\(id).\(UUID().uuidString)"
            let registered = BGTaskScheduler.shared.register(forTaskWithIdentifier: identifier, using: .main) { task in
                MainActor.assumeIsolated {
                    let task = task as! BGContinuedProcessingTask
                    // The core cannot stop an export: a cancel ends the system's task, the export goes on while the app runs.
                    task.expirationHandler = { task.progress.cancel() }
                    task.progress.totalUnitCount = 1000
                    Task {
                        while let progress = self.exporting[id], !task.progress.isCancelled {
                            let done = progress.tracks.reduce(0, +) / Float(max(progress.tracks.count, 1))
                            task.progress.completedUnitCount = Int64(done * 1000)
                            if let left = progress.secondsLeft {
                                task.updateTitle(task.title, subtitle: "About \(duration(frames: UInt64(left), rate: 1)) left")
                            }
                            try? await Task.sleep(for: .milliseconds(250))
                        }
                        task.setTaskCompleted(success: !task.progress.isCancelled)
                    }
                }
            }
            let request = BGContinuedProcessingTaskRequest(identifier: identifier, title: "Exporting \(title.isEmpty ? "Untitled" : title)", subtitle: "Starting…")
            request.strategy = .fail
            // Without the system's task the export still runs, as long as the app does.
            if registered { try? BGTaskScheduler.shared.submit(request) }
        }
        #endif
        Task {
            while exporting[id] != nil {
                try? await Task.sleep(for: .milliseconds(250))
                if exporting[id] != nil, let progress = ripper.exportProgress(album: id) { exporting[id] = progress }
            }
        }
        Task {
            let result = await Task.detached { Result { try ripper.export(album: id) } }.value
            exporting[id] = nil
            if let exported = run({ try result.get() }) {
                let title = album(id)?.title ?? ""
                notice = "\(title.isEmpty ? "Untitled" : title): \(exported.count) tracks exported"
                albums = await detached { try $0.albums() } ?? albums
            }
        }
    }

    /// Runs a ripper call that returns the album it changed; on a failure, the albums are read again.
    func change(_ body: (Ripper) throws -> Album) {
        apply(run { try body(ripper) })
    }

    /// `change` off the main actor, for the calls that block.
    func changeDetached(_ body: @escaping @Sendable (Ripper) throws -> Album) async {
        apply(await detached(body))
    }

    private func apply(_ album: Album?) {
        if let album {
            if let i = albums.firstIndex(where: { $0.id == album.id }) { albums[i] = album }
        } else {
            run { albums = try ripper.albums() }
        }
    }

    /// `run` off the main actor, for the calls that block.
    func detached<T: Sendable>(_ body: @escaping @Sendable (Ripper) throws -> T) async -> T? {
        let ripper = ripper
        let result = await Task.detached { Result { try body(ripper) } }.value
        return run { try result.get() }
    }

    @discardableResult
    func run<T>(_ body: () throws -> T) -> T? {
        do { return try body() } catch {
            self.error = "\(error)"
            return nil
        }
    }
}

func duration(frames: UInt64, rate: UInt32) -> String {
    minutes(Double(frames / UInt64(max(rate, 1))))
}

/// Why side `index` may not sound as cut, when it is worth saying.
func speedWarning(_ side: Side, index: Int) -> String? {
    guard let speed = side.speed, speedWarns(check: speed) else { return nil }
    let name = sideName(index: UInt32(index))
    if speed.wrongRpm {
        return speed.ratio > 1 ? "Side \(name) was likely played at 45 instead of 33" : "Side \(name) was likely played at 33 instead of 45"
    }
    guard let lengths = speed.lengths else { return nil }
    let percent = Int((abs(1 / lengths - 1) * 100).rounded())
    return "Side \(name) lasts \(percent) % \(lengths < 1 ? "longer" : "shorter") than the release says: check the speed or the split"
}
