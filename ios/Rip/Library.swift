import Foundation
import Observation

/// The albums, kept in step with the ripper's: every change is saved at once.
@MainActor @Observable final class Library {
    let ripper: Ripper
    private(set) var albums: [Album] = []
    var error: String?

    /// On a Mac, `~/Music/Rip`; on iOS, the app's Documents, which the Files app shows.
    static let folder: URL = {
        #if os(macOS)
        URL.musicDirectory.appending(path: "Rip")
        #else
        URL.documentsDirectory
        #endif
    }()

    init() {
        ripper = Ripper(library: Self.folder.appending(path: "Takes").path(), music: Self.folder.appending(path: "Music").path())
        run { albums = try ripper.albums() }
    }

    func album(_ id: String) -> Album? { albums.first { $0.id == id } }

    func create() -> Album? {
        run {
            let album = try ripper.createAlbum()
            albums.insert(album, at: 0)
            return album
        }
    }

    func save(_ album: Album) {
        run {
            try ripper.saveAlbum(album: album)
            replace(album)
        }
    }

    func delete(_ album: Album) {
        run {
            try ripper.deleteAlbum(id: album.id)
            albums.removeAll { $0.id == album.id }
        }
    }

    /// Runs a ripper call that returns the album it changed.
    func change(_ body: (Ripper) throws -> Album) {
        run { replace(try body(ripper)) }
    }

    private func replace(_ album: Album) {
        if let i = albums.firstIndex(where: { $0.id == album.id }) { albums[i] = album }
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
    let seconds = Int(frames / UInt64(max(rate, 1)))
    return String(format: "%d:%02d", seconds / 60, seconds % 60)
}
