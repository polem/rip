import SwiftUI

struct AlbumsView: View {
    @Environment(Library.self) private var library
    @Environment(Recorder.self) private var recorder
    @Binding var path: [Route]

    var body: some View {
        let unripped = library.unripped
        NavigationStack(path: $path) {
            List {
                if !unripped.isEmpty {
                    NavigationLink(value: Route.collection) {
                        LabeledContent("In your collection, not ripped", value: "\(unripped.count)")
                    }
                }
                ForEach(library.albums, id: \.id) { album in
                    NavigationLink(value: Route.album(album.id)) {
                        SongRow(title: album.title.isEmpty ? "Untitled" : album.title, subtitle: album.artist.isEmpty ? "Unknown artist" : album.artist) {
                            AsyncImage(url: library.cover(album)) { $0.resizable().scaledToFill() } placeholder: { Cover(image: nil) }
                        } trailing: {
                            if library.exporting[album.id] != nil { ProgressView() }
                        }
                    }
                    .deleteDisabled(recorder.album == album.id || library.exporting[album.id] != nil)
                }
                .onDelete { offsets in offsets.map { library.albums[$0] }.forEach(library.delete) }
            }
            .navigationTitle("Records")
            .navigationDestination(for: Route.self) { route in
                switch route {
                case .album(let id): AlbumView(id: id)
                case .record(let id): RecordView(id: id)
                case .collection: CollectionView(path: $path)
                case .music: EmptyView()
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
                if library.albums.isEmpty && unripped.isEmpty { ContentUnavailableView("No records yet", systemImage: "opticaldisc") }
            }
        }
    }
}
