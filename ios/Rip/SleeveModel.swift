import FoundationModels

/// The album's photos as the on-device language model reads them: nil without Apple Intelligence.
func modelReading(_ photos: [Photo]) async throws -> Reading? {
    guard #available(iOS 26, macOS 26, *), SystemLanguageModel.default.availability == .available else { return nil }
    let session = LanguageModelSession(instructions: """
        You read the text recognised in photos of a vinyl record's sleeve and labels, and give the release's details.
        Use only what the text shows: never invent nor guess, and leave a field empty when the text does not show it.
        Each line ends with its height relative to its photo's: the front sleeve's biggest lines are usually the artist and the title.
        A centre label shows one side: the photo's heading names it when known (Label B), else the label does (Side A, Side Two, Face B, Seite 1, Lado A, A, B, AA, B-Side). Number its tracks on that side (B1, B2), never on side A by default.
        On a label, every title line is a track of its side in order, even without numbers; a marker in its text (Side B, Face B, Seite 2, Lado B, AA, B-Side) starts another side's tracks.
        A label also prints its record label's name, the artist, the catalogue number, ℗ and © lines, the speed (33, 45 RPM), Stereo, credits (Produced by, Remixed by, Written by), publishing and matrix numbers: none of them is a track.
        A line holding only a version (Dub, Instrumental, Bonus Beats, Radio Edit) under a title is a track of its own: the title above with that version (You Can't Hide, then Dub, are You Can't Hide and You Can't Hide in its Dub version).
        A track's position is its side's letter and its number on the side: A1, A2, B1; a side's only track is just its letter. When nothing places a track on a side, as on a back sleeve listing titles without positions nor side headings, leave its position empty, or as printed (1, 2, 3).
        Keep names in their printed case, but split a track's title from its version (Vocal Mix, Dub, Club Mix, Radio Edit, Silk's Original Mix) and from its featured artists.
        """)
    return try await session.respond(to: prompt(photos), generating: Sleeve.self).content.reading
}

private func prompt(_ photos: [Photo]) -> String {
    photos.filter { $0.kind != .runout }.enumerated().map { i, photo in
        (["Photo \(i + 1), \(photo.kind.name):"] + photo.lines.map { "\($0.text) (\(Int(($0.height * 100).rounded()))%)" }).joined(separator: "\n")
    }
    .joined(separator: "\n\n")
}

// No barcode: the model makes one up when none is printed, where the core checks the scanned and printed ones' digits.
@available(iOS 26, macOS 26, *)
@Generable
private struct Sleeve {
    var artist: String
    var title: String
    @Guide(description: "The record label")
    var label: String
    @Guide(description: "As printed, e.g. XL-123 or ZTT 12IS 1")
    var catalogueNumber: String
    @Guide(description: "Four digits")
    var year: String
    var tracks: [SleeveTrack]
    @Guide(description: "Only as printed after Remixed by; empty otherwise")
    var remixer: String
    @Guide(description: "Only as printed after Produced by; empty otherwise")
    var producer: String
    @Guide(description: "Only the printed line from its ℗ or ©, e.g. ℗ 1997 Strictly Rhythm Records; empty otherwise")
    var copyright: String
    @Guide(description: "The artist to search a record catalogue by, without featured artists")
    var searchArtist: String
    @Guide(description: "The release's title to search a record catalogue by, without versions, formats nor credits")
    var searchTitle: String

    var reading: Reading {
        Reading(artist: artist, title: title, year: year, label: label, catalogueNumber: catalogueNumber, barcode: "",
                tracks: tracks.map { track in
                    let length = track.duration?.split(separator: ":").compactMap { UInt32($0) } ?? []
                    // Joined as printed, for the core's cleaner to split as it does a heuristic reading's.
                    let title = [track.title, track.featuring.map { "feat. \($0)" }, track.version.map { "(\($0))" }]
                        .compactMap { $0 }.joined(separator: " ")
                    // The model repeats the record's artist and credits, and the guest as artist, on every track.
                    return ReleaseTrack(position: track.position, title: title, artist: own(track.artist, artist, track.featuring),
                                        seconds: length.count == 2 ? length[0] * 60 + length[1] : nil, musicbrainzRecording: nil,
                                        remixer: own(track.remixer, remixer), producer: own(track.producer, producer))
                },
                remixer: remixer, producer: producer, copyright: copyright, searchArtist: searchArtist, searchTitle: searchTitle)
    }
}

/// `value`, unless it is one of `shared`.
private func own(_ value: String?, _ shared: String?...) -> String {
    guard let value, !shared.contains(where: { $0?.caseInsensitiveCompare(value) == .orderedSame }) else { return "" }
    return value
}

@available(iOS 26, macOS 26, *)
@Generable
private struct SleeveTrack {
    @Guide(description: "Its side's letter, as the photo names the side, then its number on that side: B1 for the first track under SIDE B or on Label B; empty when nothing places it on a side")
    var position: String
    @Guide(description: "Without its version nor its featured artists")
    var title: String
    @Guide(description: "As printed in brackets or after a dash, e.g. Vocal Mix or Dub; nil otherwise")
    var version: String?
    @Guide(description: "Only for a compilation track printed as Artist – Title; nil otherwise")
    var artist: String?
    @Guide(description: "Printed after feat. or ft.; nil otherwise")
    var featuring: String?
    @Guide(description: "Only as printed after Remixed by for this track, or naming its version, e.g. Armand Van Helden in Armand Van Helden Remix; nil otherwise")
    var remixer: String?
    @Guide(description: "Only as printed after Produced by for this track; nil otherwise")
    var producer: String?
    @Guide(description: "As printed, minutes:seconds")
    var duration: String?
}
