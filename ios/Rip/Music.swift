import AVFoundation
import Observation
import SwiftUI

struct Song: Identifiable, Equatable, Sendable {
    let url: URL
    let title: String
    let artist: String
    let album: String
    let disc: Int
    let number: Int
    let duration: Double
    let artwork: Data?
    let bpm: Double?
    let key: String
    /// On the record, like "A1".
    let position: String
    var id: URL { url }

    static func == (a: Song, b: Song) -> Bool { a.url == b.url }
}

struct MusicAlbum: Identifiable, Sendable {
    let title: String
    let artist: String
    let year: String
    let songs: [Song]
    let artwork: Data?
    let cover: Image?
    let added: Date
    var id: String { "\(artist)\n\(title)" }
}

/// The albums exported, read from the files' tags wherever they were exported to.
@MainActor @Observable final class Music {
    private(set) var albums: [MusicAlbum] = []

    func load(_ library: Library) async {
        let failed: [String]
        (albums, failed) = await Self.read(library.musicFolders)
        // Tracks being exported are written in place, unreadable until done.
        if !failed.isEmpty, library.exporting.isEmpty { library.error = "Unreadable: \(failed.joined(separator: ", "))" }
    }

    /// The albums, and the files whose tags could not be read.
    private nonisolated static func read(_ folders: [URL]) async -> ([MusicAlbum], [String]) {
        let files = folders.flatMap { folder in
            (FileManager.default.enumerator(at: folder, includingPropertiesForKeys: nil)?.allObjects as? [URL] ?? [])
                .filter { ["flac", "m4a"].contains($0.pathExtension.lowercased()) }
        }
        var tagged: [(song: Song, albumArtist: String, year: String, added: Date)] = []
        var failed: [String] = []
        for file in files {
            do { tagged.append(try await read(file)) } catch { failed.append("\(file.lastPathComponent) (\(error.localizedDescription))") }
        }
        let albums = Dictionary(grouping: tagged) { "\($0.albumArtist)\n\($0.song.album)" }.values
            .map { group in
                // "A1 - Title" sorts in the record's order when a track has no number.
                let songs = group.map(\.song).sorted { ($0.disc, $0.number, $0.url.lastPathComponent) < ($1.disc, $1.number, $1.url.lastPathComponent) }
                let artwork = songs.lazy.compactMap(\.artwork).first
                return MusicAlbum(title: songs[0].album, artist: group[0].albumArtist, year: group[0].year, songs: songs,
                                  artwork: artwork, cover: artwork.flatMap(Image.init(data:)), added: group.map(\.added).max() ?? .distantPast)
            }
            .sorted { ($0.artist.lowercased(), $0.title.lowercased()) < ($1.artist.lowercased(), $1.title.lowercased()) }
        return (albums, failed)
    }

    /// FLAC's Vorbis comments, else the M4A's iTunes atoms.
    private nonisolated static func read(_ file: URL) async throws -> (song: Song, albumArtist: String, year: String, added: Date) {
        let (metadata, duration) = try await AVURLAsset(url: file).load(.metadata, .duration)
        func item(_ vorbis: String, _ itunes: AVMetadataIdentifier) -> AVMetadataItem? {
            metadata.first { $0.identifier == AVMetadataIdentifier(rawValue: "vorb/\(vorbis)") || $0.identifier == itunes }
        }
        func text(_ vorbis: String, _ itunes: AVMetadataIdentifier) async -> String {
            (try? await item(vorbis, itunes)?.load(.stringValue)) ?? ""
        }
        /// "3", "3/12", or the atom's big-endian number in bytes 2 and 3.
        func number(_ vorbis: String, _ itunes: AVMetadataIdentifier) async -> Int {
            guard let item = item(vorbis, itunes) else { return 0 }
            if let text = try? await item.load(.stringValue), let number = Int(text.prefix { $0 != "/" }) { return number }
            guard let data = try? await item.load(.dataValue), data.count >= 4 else { return 0 }
            return Int(data[data.startIndex + 2]) << 8 | Int(data[data.startIndex + 3])
        }
        let artist = await text("ARTIST", .iTunesMetadataArtist)
        let albumArtist = await text("ALBUMARTIST", .iTunesMetadataAlbumArtist)
        let title = await text("TITLE", .iTunesMetadataSongName)
        let artwork = try? await metadata.first { $0.commonKey == .commonKeyArtwork }?.load(.dataValue)
        let song = Song(url: file, title: title.isEmpty ? file.deletingPathExtension().lastPathComponent : title,
                        artist: artist, album: await text("ALBUM", .iTunesMetadataAlbum),
                        disc: await number("DISCNUMBER", .iTunesMetadataDiscNumber),
                        number: await number("TRACKNUMBER", .iTunesMetadataTrackNumber),
                        duration: duration.seconds, artwork: artwork,
                        bpm: Double(await text("BPM", .iTunesMetadataBeatsPerMin)),
                        key: await text("INITIALKEY", AVMetadataIdentifier(rawValue: "itlk/com.apple.iTunes.initialkey")),
                        position: await text("VINYLTRACK", AVMetadataIdentifier(rawValue: "itlk/com.apple.iTunes.VINYLTRACK")))
        let added = (try? file.resourceValues(forKeys: [.creationDateKey]).creationDate) ?? .distantPast
        return (song, albumArtist.isEmpty ? artist : albumArtist, await text("DATE", .iTunesMetadataReleaseDate), added)
    }
}

#if os(iOS)
typealias PlatformImage = UIImage
#else
typealias PlatformImage = NSImage
#endif

extension Image {
    init?(data: Data) {
        guard let image = PlatformImage(data: data) else { return nil }
        #if os(iOS)
        self.init(uiImage: image)
        #else
        self.init(nsImage: image)
        #endif
    }
}

func minutes(_ seconds: Double) -> String {
    let duration = Duration.seconds(max(0, seconds.isFinite ? seconds : 0))
    return duration.formatted(.time(pattern: duration < .seconds(3600) ? .minuteSecond : .hourMinuteSecond))
}
