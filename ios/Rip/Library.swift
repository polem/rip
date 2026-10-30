import Foundation
import Observation

/// The albums, kept in step with the ripper's: every change is saved at once.
@MainActor @Observable final class Library {
    let ripper: Ripper
    private(set) var albums: [Album] = []
    private(set) var discogsConnected = false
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
    var error: String?

    /// On a Mac, `~/Music/Rip`; on iOS, the app's Documents, which the Files app shows.
    static let folder: URL = {
        #if os(macOS)
        URL.musicDirectory.appending(path: "Rip")
        #else
        URL.documentsDirectory
        #endif
    }()

    private static let takes = folder.appending(path: "Takes")

    init() {
        ripper = try! Ripper(library: Self.takes.path(), music: Self.folder.appending(path: "Music").path(), encoder: AudioToolboxEncoder())
        if let saved = Keychain.read("discogs")?.split(separator: "\n").map(String.init), saved.count == 2 {
            ripper.setDiscogsToken(token: saved[0], secret: saved[1])
            discogsConnected = true
        }
        acoustidKey = Keychain.read("acoustid")
        ripper.setAcoustidKey(key: acoustidKey)
        ripper.setSources(sources: sources)
        Task { albums = await detached { try $0.albums() } ?? [] }
    }

    func album(_ id: String) -> Album? { albums.first { $0.id == id } }

    /// Discogs searches only as a signed-in user.
    var sources: [Source] {
        (searchDiscogs && discogsConnected ? [.discogs] : []) + (searchMusicBrainz ? [.musicBrainz] : [])
    }

    func cover(_ album: Album) -> URL? {
        album.cover.map { Self.takes.appending(path: album.id).appending(path: $0) }
    }

    func setDiscogsToken(_ token: DiscogsToken?) throws {
        try Keychain.write("discogs", token.map { "\($0.token)\n\($0.secret)" })
        ripper.setDiscogsToken(token: token?.token, secret: token?.secret)
        discogsConnected = token != nil
        ripper.setSources(sources: sources)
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
    let seconds = Duration.seconds(frames / UInt64(max(rate, 1)))
    return seconds.formatted(.time(pattern: seconds < .seconds(3600) ? .minuteSecond : .hourMinuteSecond))
}

/// Why side `index` may not sound as cut, when it is worth saying.
func speedWarning(_ side: Side, index: Int) -> String? {
    guard let speed = side.speed, speedWarns(check: speed) else { return nil }
    let name = sideName(index: UInt32(index))
    if speed.wrongRpm {
        return speed.ratio > 1 ? "Side \(name) was likely played at 45 instead of 33" : "Side \(name) was likely played at 33 instead of 45"
    }
    let percent = abs(speed.ratio - 1) * 100
    return "Side \(name) plays \(percent.formatted(.number.precision(.fractionLength(1)))) % \(speed.ratio > 1 ? "fast" : "slow") — check the pitch control"
}
