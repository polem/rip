import SwiftUI

struct AlbumView: View {
    @Environment(Library.self) private var library
    let id: String
    @State private var recording = false
    @State private var exporting = false
    @State private var exported: [Exported]?
    @State private var analysing = false

    var body: some View {
        if let album = library.album(id) {
            form(album)
        }
    }

    private func form(_ album: Album) -> some View {
        let field = { (keyPath: WritableKeyPath<Album, String>) in
            Binding(get: { album[keyPath: keyPath] }, set: { value in
                var details = album
                details[keyPath: keyPath] = value
                library.change { try $0.setDetails(id: id, artist: details.artist, title: details.title, year: details.year) }
            })
        }
        return Form {
            if let cover = library.cover(album) {
                AsyncImage(url: cover) { $0.resizable().scaledToFit() } placeholder: { ProgressView() }
                    // Applying another release rewrites the same file.
                    .id(album.discogsId ?? album.musicbrainzId)
                    .frame(maxWidth: .infinity, maxHeight: 280)
            }
            Section("Record") {
                TextField("Artist", text: field(\.artist))
                TextField("Title", text: field(\.title))
                TextField("Year", text: field(\.year))
                NavigationLink {
                    IdentifyView(id: id)
                } label: {
                    Label("Identify", systemImage: "text.viewfinder")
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
                }
                .onDelete { offsets in
                    for index in offsets.sorted(by: >) {
                        library.change { try $0.deleteSide(album: id, side: UInt32(index)) }
                    }
                }
                Button("Record side \(sideName(index: UInt32(album.sides.count)))", systemImage: "record.circle") { recording = true }
            }
            Section("Sound") {
                SoundControls(sound: album.sound) { sound in
                    library.change { try $0.setSound(album: id, track: nil, sound: sound) }
                }
            }
            Section {
                HStack {
                    Button(analysing ? "Analysing…" : "Analyse", systemImage: "metronome") { analyse() }
                        .disabled(analysing || album.sides.isEmpty)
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
                    .disabled(exporting || album.sides.isEmpty)
            } footer: {
                Text("Into \(Library.folder.appending(path: "Music").path(percentEncoded: false))")
            }
        }
        .navigationTitle(album.title.isEmpty ? "Untitled" : album.title)
        .sheet(isPresented: $recording) { RecordView(id: id) }
        .alert("Exported", isPresented: Binding(get: { exported != nil }, set: { if !$0 { exported = nil } })) {
        } message: {
            Text("\(exported?.count ?? 0) tracks")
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
