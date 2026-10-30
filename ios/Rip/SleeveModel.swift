import FoundationModels

/// The album's photos as the on-device language model reads them: nil without Apple Intelligence.
func modelReading(_ photos: [Photo]) async throws -> Reading? {
    guard #available(iOS 26, macOS 26, *), SystemLanguageModel.default.availability == .available else { return nil }
    let session = LanguageModelSession(instructions: """
        You read the text recognised in photos of a vinyl record's sleeve and labels, and give the release's details.
        Use only what the text shows: never invent nor guess, and leave a field empty when the text does not show it.
        Each line ends with its height relative to its photo's: the front sleeve's biggest lines are usually the artist and the title.
        A centre label shows one side, named on it as Side A, Side B, A, B or AA: number its tracks on that side (under SIDE B: B1, B2), never on side A by default.
        A track's position is its side's letter and its number on the side: A1, A2, B1; a side's only track is just its letter.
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

    var reading: Reading {
        Reading(artist: artist, title: title, year: year, label: label, catalogueNumber: catalogueNumber, barcode: "",
                tracks: tracks.map { track in
                    let length = track.duration?.split(separator: ":").compactMap { UInt32($0) } ?? []
                    // The model repeats the record's artist on every track.
                    let own = track.artist?.caseInsensitiveCompare(artist) == .orderedSame ? nil : track.artist
                    return ReleaseTrack(position: track.position, title: track.title, artist: own ?? "",
                                        seconds: length.count == 2 ? length[0] * 60 + length[1] : nil, musicbrainzRecording: nil)
                })
    }
}

@available(iOS 26, macOS 26, *)
@Generable
private struct SleeveTrack {
    @Guide(description: "Its side's letter, as the photo names the side, then its number on that side: B1 for the first track under SIDE B")
    var position: String
    var title: String
    @Guide(description: "Only for a compilation track printed as Artist – Title; nil otherwise")
    var artist: String?
    @Guide(description: "As printed, minutes:seconds")
    var duration: String?
}
