import AuthenticationServices
import SwiftUI

struct AlbumView: View {
    @Environment(Library.self) private var library
    @Environment(Recorder.self) private var recorder
    let id: String
    @State private var exporting = false
    @State private var exported: [Exported]?
    @State private var progress: ExportProgress?
    @State private var analysing = false
    @State private var confirmingSubmission = false
    @State private var submitting = false
    @State private var submitted: Int?
    @State private var confirmingSeed = false
    @State private var searching = false
    @State private var candidates: [Candidate]?
    @State private var undoable = false
    @Environment(\.webAuthenticationSession) private var session

    var body: some View {
        if let album = library.album(id) {
            form(album)
        }
    }

    private func form(_ album: Album) -> some View {
        Form {
            if let cover = library.cover(album) {
                AsyncImage(url: cover) { $0.resizable().scaledToFit() } placeholder: { ProgressView() }
                    // Applying another release rewrites the same file.
                    .id([album.cover, album.discogsId ?? album.musicbrainzId])
                    .clipShape(.rect(cornerRadius: 20))
                    .frame(maxWidth: .infinity, maxHeight: 280)
            }
            Section("Record") {
                DetailField(album: album, field: .artist, name: "Artist")
                DetailField(album: album, field: .title, name: "Album title")
                DetailField(album: album, field: .year, name: "Year")
                DetailField(album: album, field: .label, name: "Label")
                DetailField(album: album, field: .catalogueNumber, name: "Catalogue number")
                DetailField(album: album, field: .barcode, name: "Barcode")
                if let discogsId = album.discogsId {
                    ReleaseLink(name: "Discogs release", code: "r\(discogsId)", url: "https://www.discogs.com/release/\(discogsId)")
                }
                if let mbid = album.musicbrainzId {
                    ReleaseLink(name: "MusicBrainz release", code: mbid, url: "https://musicbrainz.org/release/\(mbid)")
                }
                SleevePhotos(id: id) { if !library.sources.isEmpty { search() } }
                if !library.sources.isEmpty {
                    Button(searching ? "Searching…" : "Search releases", systemImage: "magnifyingglass") { search() }
                        .disabled(searching)
                }
                if undoable {
                    Button("Undo release", systemImage: "arrow.uturn.backward") {
                        undoable = false
                        library.change { try $0.undoRelease(album: id) }
                    }
                }
            }
            Section("Sides") {
                ForEach(Array(album.sides.enumerated()), id: \.element.file) { index, side in
                    NavigationLink {
                        SideView(id: id, index: index)
                    } label: {
                        VStack(alignment: .leading) {
                            LabeledContent("Side \(sideName(index: UInt32(index)))",
                                           value: "\(side.tracks.count) tracks · \(duration(frames: side.frames, rate: side.rate))")
                            if let warning = speedWarning(side, index: index) {
                                Label(warning, systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.orange)
                            }
                        }
                    }
                    .deleteDisabled(recorder.album == id)
                }
                .onDelete { offsets in
                    for index in offsets.sorted(by: >) {
                        library.change { try $0.deleteSide(album: id, side: UInt32(index)) }
                    }
                }
                // One side at a time: another record's recording is reached from here too.
                let other = recorder.album.flatMap { $0 == id ? nil : $0 }
                NavigationLink(value: Route.record(other ?? id)) {
                    Label(other == nil ? "Record side \(sideName(index: UInt32(album.sides.count)))" : "Go to the recording", systemImage: "record.circle")
                }
            }
            Section("Sound") {
                SoundControls(sound: album.sound) { sound in
                    library.change { try $0.setSound(album: id, track: nil, sound: sound) }
                }
            }
            Section {
                HStack {
                    Button(analysing ? "Analysing…" : "Analyse", systemImage: "metronome") { analyse() }
                        .disabled(analysing || album.sides.isEmpty || recorder.album == id)
                    if analysing {
                        Spacer()
                        ProgressView()
                    }
                }
            } footer: {
                Text("Measures each track's tempo and key, and checks each side's speed.")
            }
            Section {
                Picker("Format", selection: Binding(get: { album.format }, set: { format in
                    library.change { try $0.setFormat(album: id, format: format) }
                })) {
                    Text("FLAC").tag(Format.flac)
                    Text("ALAC").tag(Format.alac)
                }
                .pickerStyle(.segmented)
                Button(exporting ? "Exporting…" : "Export \(album.format == .flac ? "FLAC" : "ALAC")", systemImage: "square.and.arrow.down") { export() }
                    .disabled(exporting || album.sides.isEmpty || recorder.album == id)
                if exporting, let progress {
                    let names = album.sides.enumerated().flatMap { s, side in
                        side.tracks.enumerated().map { t, track in "\(sideName(index: UInt32(s)))\(t + 1) \(track.title)" }
                    }
                    ForEach(Array(zip(names, progress.tracks).enumerated()), id: \.offset) { _, track in
                        ProgressView(value: track.1) { Text(track.0).font(.caption) }
                    }
                    if let left = progress.secondsLeft {
                        Text("About \(duration(frames: UInt64(left), rate: 1)) left").font(.caption).foregroundStyle(.secondary)
                    }
                }
            } footer: {
                Text("Into \(library.exports.path(percentEncoded: false))")
            }
            Section("Contribute") {
                Button(submitting ? "Sending…" : "Send fingerprints to AcoustID", systemImage: "waveform") { confirmingSubmission = true }
                    .disabled(submitting || !album.sides.contains { $0.tracks.contains { $0.musicbrainzRecording != nil } })
                if album.musicbrainzId == nil {
                    Button("Add to MusicBrainz", systemImage: "plus.rectangle.on.folder") { confirmingSeed = true }
                }
            }
        }
        .navigationTitle(album.title.isEmpty ? "Untitled" : album.title)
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
        .task(id: exporting) {
            progress = nil
            while exporting, !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(250))
                progress = library.ripper.exportProgress()
            }
        }
        .alert("Exported", isPresented: Binding(get: { exported != nil }, set: { if !$0 { exported = nil } })) {
        } message: {
            Text("\(exported?.count ?? 0) tracks")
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

    private func export() {
        exporting = true
        Task { [id] in
            exported = await library.detached { try $0.export(album: id) }
            exporting = false
        }
    }
}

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
            Text(name).font(.caption).foregroundStyle(.secondary)
            TextField("", text: Binding(get: { value }, set: { set($0); typed = $0 }))
                .accessibilityLabel(name)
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
