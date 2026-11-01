import AuthenticationServices
import SwiftUI
import UniformTypeIdentifiers

struct AlbumView: View {
    @Environment(Library.self) private var library
    @Environment(Recorder.self) private var recorder
    @Environment(Music.self) private var music
    @Environment(Player.self) private var player
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    let id: String
    @State private var tab: AlbumTab?
    @State private var analysing = false
    @State private var confirmingSubmission = false
    @State private var submitting = false
    @State private var submitted: Int?
    @State private var confirmingSeed = false
    @State private var confirmingDelete = false
    @State private var searching = false
    @State private var candidates: [Candidate]?
    @State private var undoable = false
    /// The cover, for the tracks played from their takes.
    @State private var artwork: Data?
    @Environment(\.webAuthenticationSession) private var session
    #if os(macOS)
    @State private var editing: Int?
    /// Whose file importer the window's menu command shares: a second one on this page would not present.
    @Environment(MacShell.self) private var shell
    #else
    @State private var choosingFile = false
    #endif

    var body: some View {
        if let album = library.album(id) {
            form(album)
        }
    }

    private func form(_ album: Album) -> some View {
        let selected = tab ?? (album.sides.isEmpty && !identified(album) ? .details : .sides)
        return Group {
            #if os(macOS)
            page(album, selected)
            #else
            Form {
                // A header, not a row: a row would turn the record link into a whole-row disclosure.
                Section {} header: { header(album) }
                switch selected {
                case .sides: sides(album)
                case .details: details(album)
                case .sound: sound(album)
                }
            }
            .scrollContentBackground(.hidden)
            #endif
        }
        .background(Color.grouped)
        .navigationTitle(album.title.isEmpty ? "Untitled" : album.title)
        .toolbarTitleDisplayMode(.inline)
        // The header shows the title; it stays the navigation title for the back button of the screens pushed from here.
        #if os(iOS)
        .toolbar {
            ToolbarItem(placement: .principal) { picker(selected) }
            ToolbarItem(placement: .primaryAction) { more(album) }
        }
        #endif
        .sensoryFeedback(.success, trigger: album.lastExport?.at)
        .task(id: album.cover) { artwork = library.cover(album).flatMap { try? Data(contentsOf: $0) } }
        // Measured ahead, a track played from its take is normalised from its start: a take that cannot be measured
        // fails as it plays.
        .task(id: album.lastExport?.at) {
            if case .current = exportState(album: album) {
                if exported(album) == nil { await music.load(library.musicFolders) }
            } else if album.sides.contains(where: { hasTake(album, $0) }) {
                let (ripper, id) = (library.ripper, id)
                await Task.detached { _ = try? ripper.measureGain(album: id) }.value
            }
        }
        #if os(iOS)
        .fileImporter(isPresented: $choosingFile, allowedContentTypes: [.audio]) { recorder.importSide($0, into: id) }
        #endif
        .sheet(isPresented: Binding(get: { candidates != nil }, set: { if !$0 { candidates = nil } })) {
            NavigationStack {
                Form {
                    CandidatesSection(id: id, candidates: candidates ?? []) {
                        candidates = nil
                        undoable = true
                    }
                }
                .navigationTitle("Releases")
                .toolbar { Button("Cancel") { candidates = nil } }
            }
        }
        .alert("Send fingerprints to AcoustID?", isPresented: $confirmingSubmission) {
            Button("Send") { submit() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Each track identified on MusicBrainz is sent as its audio fingerprint, length and MusicBrainz recording id, in the name of your AcoustID account.")
        }
        .alert("Sent", isPresented: Binding(get: { submitted != nil }, set: { if !$0 { submitted = nil } })) {
        } message: {
            Text("\(submitted ?? 0) fingerprints submitted to AcoustID")
        }
        .alert("Add to MusicBrainz?", isPresented: $confirmingSeed) {
            Button("Open MusicBrainz") { Task { await addToMusicBrainz() } }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Opens MusicBrainz's release editor filled with this record and its measured track lengths. Nothing is added until you submit it there.")
        }
        .confirmationDialog("Delete this record?", isPresented: $confirmingDelete, titleVisibility: .visible) {
            Button("Delete Record", role: .destructive) {
                dismiss()
                library.delete(album)
            }
        } message: {
            Text("Its recorded sides and photos are deleted. Exported tracks stay in your music folder.")
        }
    }

    private func identified(_ album: Album) -> Bool { album.discogsId != nil || album.musicbrainzId != nil }

    private func more(_ album: Album) -> some View {
        Menu {
            Button { analyse() } label: {
                Text(analysing ? "Analysing…" : "Analyse")
                Text("Tempo, key and speed of each side")
                Image(systemName: "metronome")
            }
            .disabled(analysing || album.sides.isEmpty || recorder.album == id || !album.sides.allSatisfy { hasTake(album, $0) })
            Button(submitting ? "Sending…" : "Send fingerprints to AcoustID", systemImage: "waveform") { confirmingSubmission = true }
                .disabled(submitting || !album.sides.contains { $0.tracks.contains { $0.musicbrainzRecording != nil } })
            if album.musicbrainzId == nil {
                Button("Add to MusicBrainz", systemImage: "plus.rectangle.on.folder") { confirmingSeed = true }
            }
            Divider()
            Button("Delete Record", systemImage: "trash", role: .destructive) { confirmingDelete = true }
                .disabled(recorder.album == id || library.exporting[id] != nil)
        } label: {
            if analysing || submitting {
                ProgressView()
            } else {
                Label("More", systemImage: "ellipsis")
            }
        }
    }

    private func picker(_ selected: AlbumTab) -> some View {
        Picker("Section", selection: Binding(get: { selected }, set: { tab = $0 })) {
            Text("Sides").tag(AlbumTab.sides)
            Text("Details").tag(AlbumTab.details)
            Text("Sound").tag(AlbumTab.sound)
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .fixedSize()
    }

    private func header(_ album: Album) -> some View {
        let layout = dynamicTypeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 16))
            : AnyLayout(HStackLayout(alignment: .top, spacing: 16))
        return layout {
            cover(album)
            .frame(width: 120, height: 120)
            .clipShape(.rect(cornerRadius: 16))
            VStack(alignment: .leading, spacing: 4) {
                Text(album.title.isEmpty ? "Untitled" : album.title).font(.title3.bold()).lineLimit(2)
                Text(album.artist.isEmpty ? "Unknown artist" : album.artist).foregroundStyle(.secondary).lineLimit(1)
                let release = [album.year, [album.label, album.catalogueNumber].filter { !$0.isEmpty }.joined(separator: " ")]
                    .filter { !$0.isEmpty }
                    .joined(separator: " · ")
                if !release.isEmpty {
                    Text(release).font(.footnote).foregroundStyle(.secondary).lineLimit(1)
                }
                Text(album.discogsId != nil ? "Discogs" : album.musicbrainzId != nil ? "MusicBrainz" : "Not identified")
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(Color.card, in: .capsule)
                Spacer(minLength: 8)
                primaryAction(album)
            }
            .frame(maxWidth: .infinity, minHeight: 120, alignment: .leading)
        }
        .font(.body)
        .foregroundStyle(.primary)
        .textCase(nil)
        .listRowInsets(EdgeInsets())
        .padding(.bottom, 4)
    }

    @ViewBuilder private func cover(_ album: Album) -> some View {
        if let cover = library.cover(album) {
            AsyncImage(url: cover) { $0.resizable().scaledToFill() } placeholder: { Color.card }
                // Applying another release rewrites the same file.
                .id([album.cover, album.discogsId ?? album.musicbrainzId])
        } else {
            Image(systemName: "opticaldisc")
                .font(.largeTitle)
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(Color.card)
        }
    }

    /// Records imported from another device come without their takes: those sides show, but nothing plays or exports.
    private func hasTake(_ album: Album, _ side: Side) -> Bool {
        FileManager.default.fileExists(atPath: library.file(album, side.file).path(percentEncoded: false))
    }

    @ViewBuilder private func primaryAction(_ album: Album) -> some View {
        if recorder.album != nil || album.sides.isEmpty {
            recordLink(album).buttonStyle(.borderedProminent)
        } else if let progress = library.exporting[id] {
            let left = progress.secondsLeft.map { "About \(duration(frames: UInt64($0), rate: 1)) left" }
            if progress.tracks.isEmpty {
                ProgressView { Text("Exporting…").font(.caption) }
            } else {
                ProgressView(value: progress.tracks.reduce(0, +) / Float(progress.tracks.count)) {
                    Text("Exporting…").font(.caption)
                } currentValueLabel: {
                    if let left { Text(left).font(.caption2) }
                }
            }
        } else if !identified(album) && album.title.trimmingCharacters(in: .whitespaces).isEmpty {
            Button("Identify", systemImage: "magnifyingglass") { tab = .details }
                .buttonStyle(.borderedProminent)
        } else if case .current(let at) = exportState(album: album) {
            VStack(alignment: .leading, spacing: 4) {
                Button("Play", systemImage: "play.fill") { play(album) }
                    .buttonStyle(.borderedProminent)
                Label("Exported \(Date(timeIntervalSince1970: TimeInterval(at)).formatted(date: .abbreviated, time: .omitted))",
                      systemImage: "checkmark.circle.fill")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        } else {
            VStack(alignment: .leading, spacing: 4) {
                let takes = album.sides.allSatisfy { hasTake(album, $0) }
                Button(album.lastExport == nil ? "Export" : "Export again", systemImage: "square.and.arrow.down") { library.export(id) }
                    .buttonStyle(.borderedProminent)
                    .disabled(!takes)
                Text(takes ? album.format == .flac ? "FLAC" : "ALAC" : "Recordings not on this device").font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    /// The exported tracks, read again: the library may not hold them yet, or hold them as exported before.
    private func play(_ album: Album) {
        Task {
            await music.load(library.musicFolders)
            if let exported = exported(album) { player.play(exported.songs) }
        }
    }

    private func exported(_ album: Album) -> MusicAlbum? {
        let (artist, title) = (album.artist.trimmingCharacters(in: .whitespaces), album.title.trimmingCharacters(in: .whitespaces))
        return music.albums.first { $0.artist == (artist.isEmpty ? "Unknown Artist" : artist) && $0.title == (title.isEmpty ? "Unknown Album" : title) }
    }

    /// What each track plays, side by side: its exported song while the export is current, else its take through the
    /// record's sound, nothing without either.
    private func songs(_ album: Album) -> [[Song?]] {
        var exported: [Song] = []
        if case .current = exportState(album: album) { exported = self.exported(album)?.songs ?? [] }
        var number = 0
        return album.sides.enumerated().map { index, side in
            let take = hasTake(album, side)
            return side.tracks.enumerated().map { n, track in
                number += 1
                // As export names it: a side of one track is the side's letter alone.
                let position = sideName(index: UInt32(index)) + (side.tracks.count == 1 ? "" : "\(n + 1)")
                if let song = exported.first(where: { $0.position == position }) { return song }
                guard take else { return nil }
                return Song(url: TakeLoader.url(album: id, side: index, track: n), title: track.title.isEmpty ? "Track \(n + 1)" : track.title,
                            artist: track.artist.isEmpty ? album.artist : track.artist, album: album.title, disc: 0, number: number,
                            duration: Double(track.end - track.start) / Double(side.rate), artwork: artwork, bpm: track.bpm,
                            key: track.key ?? "", position: position)
            }
        }
    }

    /// Plays on through the record's other tracks.
    private func play(_ song: Song, at seconds: Double = 0, in songs: [[Song?]]) {
        let queue = songs.joined().compactMap { $0 }
        player.play(queue, from: queue.firstIndex(of: song)!, at: seconds)
    }

    /// One side at a time: another record's recording is reached from here too, this one's import shows how far it is.
    @ViewBuilder private func recordLink(_ album: Album) -> some View {
        let other = recorder.album.flatMap { $0 == id ? nil : $0 }
        if other == nil, recorder.importing != nil {
            HStack {
                ProgressView(value: recorder.imported) { Text("Importing side \(sideName(index: recorder.side))…").font(.caption) }
                    .frame(minWidth: 160)
                Button("Cancel", role: .cancel) { recorder.stop(cancel: true) }.disabled(recorder.busy)
            }
        } else {
            NavigationLink(value: Route.record(other ?? id)) {
                Label(other != nil ? "Go to the recording"
                      : recorder.album == id && recorder.recording ? "Recording side \(sideName(index: recorder.side))"
                      : "Record side \(sideName(index: UInt32(album.sides.count)))",
                      systemImage: "record.circle")
            }
        }
    }

    private var importLink: some View {
        Button("Import side from file…", systemImage: "square.and.arrow.down.on.square") {
            #if os(macOS)
            shell.importSide()
            #else
            choosingFile = true
            #endif
        }
    }

    @ViewBuilder private func sides(_ album: Album) -> some View {
        let songs = songs(album)
        ForEach(Array(album.sides.enumerated()), id: \.element.file) { index, side in
            let name = sideName(index: UInt32(index))
            Section {
                NavigationLink {
                    SideView(id: id, index: index)
                } label: {
                    VStack(alignment: .leading, spacing: 8) {
                        HStack(alignment: .firstTextBaseline) {
                            Text("Side \(name)").font(.headline)
                            Spacer()
                            Text("\(side.tracks.count) tracks · \(duration(frames: side.frames, rate: side.rate))")
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                                .monospacedDigit()
                        }
                        SideStrip(id: id, index: index, side: side, songs: songs[index]) { play($0, at: $1, in: songs) }
                        if let warning = speedWarning(side, index: index) {
                            Label(warning, systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.orange)
                        }
                    }
                    .padding(.vertical, 4)
                }
                // The take in progress becomes the next side: deleting one would move it.
                .swipeActions {
                    if recorder.album != id {
                        Button("Delete Side", systemImage: "trash", role: .destructive) {
                            library.change { try $0.deleteSide(album: id, side: UInt32(index)) }
                        }
                    }
                }
                ForEach(Array(side.tracks.enumerated()), id: \.offset) { number, track in
                    let song = songs[index][number]
                    HStack(spacing: 12) {
                        Text("\(name)\(number + 1)").monospacedDigit().foregroundStyle(.secondary).frame(minWidth: 28, alignment: .leading)
                        Text(track.title.isEmpty ? "Track \(number + 1)" : track.title).lineLimit(1)
                            .foregroundStyle(song != nil && player.current == song ? Color.accentColor : .primary)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        Tempo(bpm: track.bpm, key: track.key)
                        Text(duration(frames: track.end - track.start, rate: side.rate)).monospacedDigit().foregroundStyle(.secondary)
                    }
                    .font(.callout)
                    .contentShape(Rectangle())
                    .onTapGesture { if let song { play(song, in: songs) } }
                }
            }
        }
        Section {
            recordLink(album)
            if recorder.album == nil { importLink }
        }
    }

    @ViewBuilder private func details(_ album: Album) -> some View {
        if identified(album) {
            Section("Release") {
                HStack(spacing: 12) {
                    AsyncImage(url: library.cover(album)) { $0.resizable().scaledToFill() } placeholder: { Color.grouped }
                        .id([album.cover, album.discogsId ?? album.musicbrainzId])
                        .frame(width: 56, height: 56)
                        .clipShape(.rect(cornerRadius: 10))
                    VStack(alignment: .leading, spacing: 2) {
                        Text([album.artist, album.title].filter { !$0.isEmpty }.joined(separator: " – ")).font(.headline)
                        Group {
                            Text([album.label, album.catalogueNumber, album.country].filter { !$0.isEmpty }.joined(separator: " · "))
                            Text([album.size, album.year].filter { !$0.isEmpty }.joined(separator: " · "))
                        }
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                    }
                }
                if let discogsId = album.discogsId {
                    ReleaseLink(name: "Discogs", code: "r\(discogsId)", url: "https://www.discogs.com/release/\(discogsId)")
                    if library.discogsConnected { CollectionStatus(album: album) }
                }
                if let mbid = album.musicbrainzId {
                    ReleaseLink(name: "MusicBrainz", code: mbid, url: "https://musicbrainz.org/release/\(mbid)")
                }
                if !library.sources.isEmpty {
                    Button(searching ? "Searching…" : "Change release", systemImage: "arrow.triangle.2.circlepath") { search() }
                        .disabled(searching)
                }
                undo
            }
            Section("Sleeve photos") {
                SleevePhotos(id: id, prominent: false) { if !library.sources.isEmpty { search() } }
            }
        } else {
            Section {
                SleevePhotos(id: id, prominent: true) { if !library.sources.isEmpty { search() } }
                if !library.sources.isEmpty {
                    Button(searching ? "Searching…" : "Search releases", systemImage: "magnifyingglass") { search() }
                        .disabled(searching)
                }
                undo
            } footer: {
                Text("The sleeve's and labels' text names the record and finds its release.")
            }
        }
        Section("Album") {
            DetailField(album: album, field: .artist, name: "Artist")
            DetailField(album: album, field: .title, name: "Album title")
            DetailField(album: album, field: .year, name: "Year")
            DetailField(album: album, field: .label, name: "Label")
            DetailField(album: album, field: .catalogueNumber, name: "Catalogue number")
            DetailField(album: album, field: .barcode, name: "Barcode")
        }
    }

    @ViewBuilder private var undo: some View {
        if undoable {
            Button("Undo release", systemImage: "arrow.uturn.backward") {
                undoable = false
                library.change { try $0.undoRelease(album: id) }
            }
        }
    }

    @ViewBuilder private func sound(_ album: Album) -> some View {
        SoundControls(sound: album.sound) { sound in
            library.change { try $0.setSound(album: id, track: nil, sound: sound) }
        }
        Section {
            Picker("Format", selection: Binding(get: { album.format }, set: { format in
                library.change { try $0.setFormat(album: id, format: format) }
            })) {
                Text("FLAC").tag(Format.flac)
                Text("ALAC").tag(Format.alac)
            }
            .pickerStyle(.segmented)
        } header: {
            Text("Export as")
        } footer: {
            Text("Into the “\(library.exports.lastPathComponent)” folder")
        }
    }

    private func search() {
        searching = true
        Task { [id] in
            candidates = await library.detached { try $0.searchAlbum(album: id) }
            searching = false
        }
    }

    private func submit() {
        submitting = true
        Task { [id] in
            submitted = await library.detached { try $0.submitFingerprints(album: id) }?.count
            submitting = false
        }
    }

    /// MusicBrainz's editor comes back to `rip://musicbrainz?release_mbid=` once the release is added.
    private func addToMusicBrainz() async {
        guard let page = library.run({ try servePage(page: library.ripper.musicbrainzSeed(album: id)) }) else { return }
        let callback: URL
        do {
            callback = try await session.authenticate(using: URL(string: page)!, callbackURLScheme: "rip")
        } catch let error as ASWebAuthenticationSessionError where error.code == .canceledLogin {
            return
        } catch {
            library.error = "\(error)"
            return
        }
        if let mbid = URLComponents(url: callback, resolvingAgainstBaseURL: false)?.queryItems?.first(where: { $0.name == "release_mbid" })?.value {
            library.change { try $0.setMusicbrainzId(album: id, mbid: mbid) }
        }
    }

    private func analyse() {
        analysing = true
        Task { [id] in
            await library.changeDetached { try $0.analyse(album: id) }
            analysing = false
        }
    }
}

private enum AlbumTab { case sides, details, sound }

/// A release's code, which opens its page in the catalogue and is copied from its menu.
private struct ReleaseLink: View {
    let name: String
    let code: String
    let url: String

    var body: some View {
        LabeledContent(name) {
            Link(code, destination: URL(string: url)!)
        }
        .contextMenu {
            Button("Copy", systemImage: "doc.on.doc") {
                #if os(iOS)
                UIPasteboard.general.string = code
                #else
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(code, forType: .string)
                #endif
            }
        }
    }
}

/// A field of the album, with what its photos show and, as it is typed, what the catalogues know, to tap in.
private struct DetailField: View {
    @Environment(Library.self) private var library
    let album: Album
    let field: Field
    let name: String
    @State private var typed: String?
    @State private var online: [String] = []

    var body: some View {
        let value = album[keyPath: field.value]
        var seen: Set<String> = [value]
        let chips = (online + photoSuggestions(photos: album.photos, field: field)).filter { seen.insert($0).inserted }
        VStack(alignment: .leading, spacing: 2) {
            #if os(macOS)
            LabeledContent(name) {
                TextField(name, text: Binding(get: { value }, set: { set($0); typed = $0 }))
                    .labelsHidden()
                    .textFieldStyle(.plain)
                    .multilineTextAlignment(.trailing)
            }
            #else
            Text(name).font(.caption).foregroundStyle(.secondary)
            TextField("", text: Binding(get: { value }, set: { set($0); typed = $0 }))
                .accessibilityLabel(name)
            #endif
            if !chips.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack {
                        ForEach(chips, id: \.self) { chip in
                            Button(chip) {
                                online = []
                                set(chip)
                            }
                                .buttonStyle(.bordered)
                                .controlSize(.small)
                        }
                    }
                }
            }
        }
        .task(id: typed) {
            online = []
            guard let typed, !typed.isEmpty, !library.sources.isEmpty,
                  (try? await Task.sleep(for: .milliseconds(400))) != nil else { return }
            let (ripper, field) = (library.ripper, field)
            let found = await Task.detached { (try? ripper.suggest(field: field, typed: typed)) ?? [] }.value
            if !Task.isCancelled { online = found }
        }
    }

    private func set(_ value: String) {
        library.change { try $0.setField(id: album.id, field: field, value: value) }
    }
}

private extension Field {
    var value: KeyPath<Album, String> {
        switch self {
        case .artist: \.artist
        case .title: \.title
        case .year: \.year
        case .label: \.label
        case .catalogueNumber: \.catalogueNumber
        case .barcode: \.barcode
        }
    }
}

/// A side's whole take as a strip, its tracks' cuts marked.
private struct SideStrip: View {
    @Environment(Library.self) private var library
    @Environment(Player.self) private var player
    let id: String
    let index: Int
    let side: Side
    /// What each of its tracks plays.
    let songs: [Song?]
    var height: CGFloat = 44
    /// Plays a song from a time in it.
    let play: (Song, Double) -> Void
    @State private var peaks: [Float] = []
    @State private var hovered: Double?
    @State private var width: CGFloat = 1

    var body: some View {
        let playing = player.current.flatMap { songs.firstIndex(of: $0) }
        TimelineView(.animation(paused: playing == nil || !player.playing)) { _ in
            Waveform(peaks: peaks, cuts: side.tracks.dropFirst().map { Double($0.start) / Double(max(side.frames, 1)) },
                     played: playing.map {
                         let (start, frames) = (Double(side.tracks[$0].start), Double(max(side.frames, 1)))
                         // An item not ready yet has no time.
                         let time = player.time.isFinite ? max(player.time, 0) : 0
                         return start / frames..<(start + time * Double(side.rate)) / frames
                     })
        }
            .frame(height: height)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = max($0, 1) }
            #if os(macOS)
            .overlay {
                GeometryReader { geometry in
                    Color.clear.contentShape(Rectangle()).onContinuousHover { phase in
                        if case .active(let point) = phase { hovered = point.x / max(geometry.size.width, 1) } else { hovered = nil }
                    }
                }
            }
            .overlay(alignment: .topLeading) {
                if let hovered, let number = side.tracks.lastIndex(where: { Double($0.start) <= hovered * Double(side.frames) }) {
                    let track = side.tracks[number]
                    Text("\(sideName(index: UInt32(index)))\(number + 1) \(track.title.isEmpty ? "Track \(number + 1)" : track.title) · \(duration(frames: track.end - track.start, rate: side.rate))")
                        .font(.caption.weight(.semibold))
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(.regularMaterial, in: .rect(cornerRadius: 4))
                        .padding(4)
                        .allowsHitTesting(false)
                }
            }
            #endif
            // Over the side's link on iOS: a tap seeks rather than opens the side, while the side plays.
            .highPriorityGesture(SpatialTapGesture().onEnded { seek(to: $0.location.x / width) }, including: playing != nil ? .all : .subviews)
            .task(id: side.file) {
                let (id, index, frames) = (id, UInt32(index), side.frames)
                peaks = await library.detached { try $0.overview(album: id, side: index, from: 0, to: frames, buckets: 160) } ?? []
            }
    }

    /// To the track at `fraction` of the side, or the one after the gap it falls in.
    private func seek(to fraction: Double) {
        let frame = UInt64(max(fraction, 0) * Double(side.frames))
        guard let number = side.tracks.firstIndex(where: { frame < $0.end }), let song = songs[number] else { return }
        let start = side.tracks[number].start
        let seconds = Double(max(frame, start) - start) / Double(side.rate)
        player.current == song ? player.seek(to: seconds) : play(song, seconds)
    }
}

#if os(macOS)
/// Music's album page: the cover beside the title and the record's actions, the sections under them in a readable width.
extension AlbumView {
    private func page(_ album: Album, _ selected: AlbumTab) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 28) {
                macHeader(album)
                picker(selected)
                switch selected {
                case .sides: macSides(album)
                case .details: macDetails(album)
                case .sound: macSound(album)
                }
            }
            .frame(maxWidth: 1000, alignment: .leading)
            .padding(32)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .navigationDestination(item: $editing) { SideView(id: id, index: $0) }
    }

    private func macHeader(_ album: Album) -> some View {
        HStack(alignment: .top, spacing: 28) {
            cover(album)
                .frame(width: 240, height: 240)
                .clipShape(.rect(cornerRadius: 12))
                .shadow(color: .black.opacity(0.14), radius: 15, y: 12)
            VStack(alignment: .leading, spacing: 6) {
                Text(album.title.isEmpty ? "Untitled" : album.title).font(.largeTitle.bold()).lineLimit(2)
                Text(album.artist.isEmpty ? "Unknown artist" : album.artist).font(.title2).foregroundStyle(.tint).lineLimit(1)
                let release = [album.year, [album.label, album.catalogueNumber].filter { !$0.isEmpty }.joined(separator: " "), album.country, album.size]
                    .filter { !$0.isEmpty }
                    .joined(separator: " · ")
                if !release.isEmpty { Text(release).foregroundStyle(.secondary).lineLimit(1) }
                Text(album.discogsId != nil ? "Discogs" : album.musicbrainzId != nil ? "MusicBrainz" : "Not identified")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(Color.card, in: .capsule)
                Spacer(minLength: 16)
                // A narrow window keeps the actions the Details and Sound tabs do not have.
                ViewThatFits(in: .horizontal) {
                    actions(album, all: true)
                    actions(album, all: false)
                }
            }
            .frame(maxWidth: .infinity, minHeight: 240, alignment: .topLeading)
        }
    }

    private func actions(_ album: Album, all: Bool) -> some View {
        HStack(alignment: .top, spacing: 10) {
            primaryAction(album).fixedSize()
            if recorder.album == nil, !album.sides.isEmpty { recordLink(album).fixedSize() }
            if recorder.album == nil { importLink.fixedSize() }
            if all {
                Menu(album.format == .flac ? "FLAC" : "ALAC") {
                    Picker("Export as", selection: formatBinding(album)) {
                        Text("FLAC").tag(Format.flac)
                        Text("ALAC").tag(Format.alac)
                    }
                    .pickerStyle(.inline)
                }
                .fixedSize()
                if identified(album), !library.sources.isEmpty {
                    Button(searching ? "Searching…" : "Change Release", systemImage: "arrow.triangle.2.circlepath") { search() }
                        .disabled(searching)
                        .fixedSize()
                }
            }
            more(album).menuIndicator(.hidden).fixedSize()
        }
        .buttonStyle(.bordered)
        .controlSize(.large)
    }

    private func formatBinding(_ album: Album) -> Binding<Format> {
        Binding(get: { album.format }, set: { format in library.change { try $0.setFormat(album: id, format: format) } })
    }

    private func macSides(_ album: Album) -> some View {
        let songs = songs(album)
        let featured = album.sides.contains { $0.tracks.contains { !$0.artist.isEmpty && $0.artist != album.artist } }
        return VStack(alignment: .leading, spacing: 36) {
            ForEach(Array(album.sides.enumerated()), id: \.element.file) { index, side in
                let name = sideName(index: UInt32(index))
                let take = hasTake(album, side)
                VStack(alignment: .leading, spacing: 10) {
                    Button { editing = index } label: {
                        HStack(alignment: .firstTextBaseline, spacing: 6) {
                            Text("Side \(name)").font(.title3.bold())
                            Text("· \(side.tracks.count) tracks · \(duration(frames: side.frames, rate: side.rate))")
                                .foregroundStyle(.secondary)
                                .monospacedDigit()
                            if take { Image(systemName: "chevron.right").font(.caption.bold()).foregroundStyle(.tertiary) }
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(!take)
                    SideStrip(id: id, index: index, side: side, songs: songs[index], height: 64) { play($0, at: $1, in: songs) }
                    if !take {
                        Label("This side's recording isn't on this Mac: it can't be edited or exported here.", systemImage: "info.circle")
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                    if let warning = speedWarning(side, index: index) {
                        Label(warning, systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.orange)
                    }
                    VStack(spacing: 0) {
                        ForEach(Array(side.tracks.enumerated()), id: \.offset) { number, track in
                            MacTrackRow(position: "\(name)\(number + 1)", title: track.title.isEmpty ? "Track \(number + 1)" : track.title,
                                        artist: featured ? track.artist : nil, bpm: track.bpm, key: track.key,
                                        time: duration(frames: track.end - track.start, rate: side.rate),
                                        song: songs[index][number], play: { play($0, in: songs) },
                                        edit: take ? { editing = index } : nil)
                        }
                    }
                }
            }
            if recorder.album == nil, !album.sides.isEmpty {
                HStack {
                    recordLink(album)
                    importLink
                }
                .buttonStyle(.bordered)
                .controlSize(.large)
            }
        }
    }

    private func card<Content: View>(_ title: String, @ViewBuilder _ content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.headline)
            VStack(alignment: .leading, spacing: 10) { content() }
                .padding(14)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color.card, in: .rect(cornerRadius: 10))
        }
    }

    private func macDetails(_ album: Album) -> some View {
        let release = VStack(alignment: .leading, spacing: 24) {
            if identified(album) {
                card("Release") {
                    HStack(spacing: 12) {
                        cover(album).frame(width: 56, height: 56).clipShape(.rect(cornerRadius: 8))
                        VStack(alignment: .leading, spacing: 2) {
                            Text([album.artist, album.title].filter { !$0.isEmpty }.joined(separator: " – ")).font(.headline)
                            Group {
                                Text([album.label, album.catalogueNumber, album.country].filter { !$0.isEmpty }.joined(separator: " · "))
                                Text([album.size, album.year].filter { !$0.isEmpty }.joined(separator: " · "))
                            }
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                        }
                    }
                    if let discogsId = album.discogsId {
                        Divider()
                        ReleaseLink(name: "Discogs", code: "r\(discogsId)", url: "https://www.discogs.com/release/\(discogsId)")
                        if library.discogsConnected { CollectionStatus(album: album) }
                    }
                    if let mbid = album.musicbrainzId {
                        Divider()
                        ReleaseLink(name: "MusicBrainz", code: mbid, url: "https://musicbrainz.org/release/\(mbid)")
                    }
                    undo
                }
                card("Sleeve photos") {
                    SleevePhotos(id: id, prominent: false) { if !library.sources.isEmpty { search() } }
                }
            } else {
                card("Identify") {
                    SleevePhotos(id: id, prominent: true) { if !library.sources.isEmpty { search() } }
                    if !library.sources.isEmpty {
                        Button(searching ? "Searching…" : "Search Releases", systemImage: "magnifyingglass") { search() }
                            .disabled(searching)
                    }
                    undo
                    Text("The sleeve's and labels' text names the record and finds its release.").font(.footnote).foregroundStyle(.secondary)
                }
            }
        }
        let fields = card("Album") {
            ForEach([(Field.artist, "Artist"), (.title, "Album title"), (.year, "Year"), (.label, "Label"),
                     (.catalogueNumber, "Catalogue number"), (.barcode, "Barcode")], id: \.1) { field, name in
                DetailField(album: album, field: field, name: name)
                if field != .barcode { Divider() }
            }
        }
        return ViewThatFits(in: .horizontal) {
            HStack(alignment: .top, spacing: 24) {
                release.frame(width: 420)
                fields.frame(minWidth: 380, idealWidth: 420)
            }
            VStack(alignment: .leading, spacing: 24) {
                release
                fields
            }
        }
    }

    private func macSound(_ album: Album) -> some View {
        VStack(alignment: .leading, spacing: 28) {
            SoundControls(sound: album.sound) { sound in
                library.change { try $0.setSound(album: id, track: nil, sound: sound) }
            }
            .tiles
            card("Export as") {
                Picker("Format", selection: formatBinding(album)) {
                    Text("FLAC").tag(Format.flac)
                    Text("ALAC").tag(Format.alac)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .fixedSize()
                Text("Into the “\(library.exports.lastPathComponent)” folder").font(.footnote).foregroundStyle(.secondary)
            }
        }
    }
}

/// A track on a side, like a row of Music's album page: double-clicked, or its play button hovered, it plays.
private struct MacTrackRow: View {
    @Environment(Player.self) private var player
    let position: String
    let title: String
    let artist: String?
    let bpm: Double?
    let key: String?
    let time: String
    let song: Song?
    let play: (Song) -> Void
    /// Without the side's take, nothing to edit.
    let edit: (() -> Void)?
    @State private var hovered = false

    var body: some View {
        HStack(spacing: 12) {
            Group {
                if hovered, let song {
                    Button("Play", systemImage: "play.fill") { play(song) }.labelStyle(.iconOnly).buttonStyle(.plain)
                } else {
                    Text(position).foregroundStyle(.secondary)
                }
            }
            .frame(width: 32, alignment: .leading)
            Text(title).foregroundStyle(song != nil && player.current == song ? Color.accentColor : .primary).frame(maxWidth: .infinity, alignment: .leading)
            if let artist { Text(artist).foregroundStyle(.secondary).frame(maxWidth: 220, alignment: .leading) }
            Text(bpm.map { "\(Int($0.rounded()))" } ?? "").foregroundStyle(.secondary).frame(width: 36, alignment: .trailing)
            Tempo(bpm: nil, key: key).frame(width: 44, alignment: .leading)
            Text(time).foregroundStyle(.secondary).frame(width: 48, alignment: .trailing)
        }
        .lineLimit(1)
        .monospacedDigit()
        .padding(.horizontal, 10)
        .frame(height: 34)
        .background(hovered ? AnyShapeStyle(.quaternary.opacity(0.6)) : AnyShapeStyle(.clear), in: .rect(cornerRadius: 6))
        .overlay(alignment: .bottom) { if !hovered { Divider().padding(.leading, 54) } }
        .contentShape(Rectangle())
        .onHover { hovered = $0 }
        .onTapGesture(count: 2) { song.map(play) }
        .contextMenu {
            Button("Play", systemImage: "play") { song.map(play) }.disabled(song == nil)
            Button("Play Next", systemImage: "text.line.first.and.arrowtriangle.forward") { song.map { player.enqueue([$0], next: true) } }
                .disabled(song == nil)
            Button("Add to Queue", systemImage: "text.line.last.and.arrowtriangle.forward") { song.map { player.enqueue([$0], next: false) } }
                .disabled(song == nil)
            Divider()
            Button("Open Side Editor", systemImage: "waveform") { edit?() }.disabled(edit == nil)
        }
    }
}
#endif
