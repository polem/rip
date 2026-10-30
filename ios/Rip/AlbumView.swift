import SwiftUI

struct AlbumView: View {
    @Environment(Library.self) private var library
    let id: String
    @State private var recording = false
    @State private var exporting = false
    @State private var exported: [String]?

    var body: some View {
        if let album = library.album(id) {
            form(album)
        }
    }

    private func form(_ album: Album) -> some View {
        let field = { (keyPath: WritableKeyPath<Album, String>) in
            Binding(get: { album[keyPath: keyPath] }, set: { value in
                var album = album
                album[keyPath: keyPath] = value
                library.save(album)
            })
        }
        return Form {
            Section("Record") {
                TextField("Artist", text: field(\.artist))
                TextField("Title", text: field(\.title))
                TextField("Year", text: field(\.year))
            }
            Section("Sides") {
                ForEach(Array(album.sides.enumerated()), id: \.element.file) { index, side in
                    NavigationLink {
                        SideView(id: id, index: index)
                    } label: {
                        LabeledContent("Side \(sideName(index: UInt32(index)))",
                                       value: "\(side.tracks.count) tracks · \(duration(frames: side.frames, rate: side.rate))")
                    }
                }
                .onDelete { offsets in
                    for index in offsets.sorted(by: >) {
                        library.change { try $0.deleteSide(album: id, side: UInt32(index)) }
                    }
                }
                Button("Record side \(sideName(index: UInt32(album.sides.count)))", systemImage: "record.circle") { recording = true }
            }
            Section {
                Button(exporting ? "Exporting…" : "Export FLAC", systemImage: "square.and.arrow.down") { export() }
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

    private func export() {
        exporting = true
        let ripper = library.ripper
        Task {
            let result = await Task.detached { Result { try ripper.export(album: id) } }.value
            exporting = false
            switch result {
            case .success(let paths): exported = paths
            case .failure(let error): library.error = "\(error)"
            }
        }
    }
}
