import SwiftUI

struct AlbumsView: View {
    @Environment(Library.self) private var library
    @Environment(Recorder.self) private var recorder
    @Binding var path: [Route]

    var body: some View {
        NavigationStack(path: $path) {
            List {
                ForEach(library.albums, id: \.id) { album in
                    NavigationLink(value: Route.album(album.id)) {
                        VStack(alignment: .leading) {
                            Text(album.title.isEmpty ? "Untitled" : album.title).font(.headline)
                            Text(album.artist.isEmpty ? "Unknown artist" : album.artist).foregroundStyle(.secondary)
                        }
                    }
                    .deleteDisabled(recorder.album == album.id)
                }
                .onDelete { offsets in offsets.map { library.albums[$0] }.forEach(library.delete) }
            }
            .navigationTitle("Records")
            .navigationDestination(for: Route.self) { route in
                switch route {
                case .album(let id): AlbumView(id: id)
                case .record(let id): RecordView(id: id)
                }
            }
            .toolbar {
                NavigationLink {
                    SettingsView()
                } label: {
                    Label("Settings", systemImage: "gear")
                }
                Button("New record", systemImage: "plus") {
                    if let album = library.create() { path.append(.album(album.id)) }
                }
            }
            .overlay {
                if library.albums.isEmpty { ContentUnavailableView("No records yet", systemImage: "opticaldisc") }
            }
        }
    }
}
