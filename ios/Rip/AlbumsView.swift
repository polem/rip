import SwiftUI

struct AlbumsView: View {
    @Environment(Library.self) private var library
    @State private var path: [String] = []

    var body: some View {
        @Bindable var library = library
        NavigationStack(path: $path) {
            List {
                ForEach(library.albums, id: \.id) { album in
                    NavigationLink(value: album.id) {
                        VStack(alignment: .leading) {
                            Text(album.title.isEmpty ? "Untitled" : album.title).font(.headline)
                            Text(album.artist.isEmpty ? "Unknown artist" : album.artist).foregroundStyle(.secondary)
                        }
                    }
                }
                .onDelete { offsets in offsets.map { library.albums[$0] }.forEach(library.delete) }
            }
            .navigationTitle("Records")
            .navigationDestination(for: String.self) { AlbumView(id: $0) }
            .toolbar {
                NavigationLink {
                    SettingsView()
                } label: {
                    Label("Settings", systemImage: "gear")
                }
                Button("New record", systemImage: "plus") {
                    if let album = library.create() { path.append(album.id) }
                }
            }
            .overlay {
                if library.albums.isEmpty { ContentUnavailableView("No records yet", systemImage: "opticaldisc") }
            }
        }
        .alert("Error", isPresented: Binding(get: { library.error != nil }, set: { if !$0 { library.error = nil } })) {
        } message: {
            Text(library.error ?? "")
        }
        .alert(library.notice ?? "", isPresented: Binding(get: { library.notice != nil }, set: { if !$0 { library.notice = nil } })) {}
    }
}
