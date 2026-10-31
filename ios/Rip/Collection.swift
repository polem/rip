import SwiftUI

/// The releases of the user's Discogs collection not ripped yet: tapping one makes a record named after it.
struct CollectionView: View {
    @Environment(Library.self) private var library
    @Binding var path: [Route]
    #if os(macOS)
    /// The sidebar's search.
    var query = ""
    #else
    @State private var query = ""
    #endif
    @State private var ripping: String?
    @State private var unripped: [Candidate] = []

    var body: some View {
        let releases = unripped.filter {
            query.isEmpty || $0.artist.localizedStandardContains(query) || $0.title.localizedStandardContains(query)
        }
        List(releases, id: \.id) { release in
            Button { rip(release) } label: {
                SongRow(title: "\(release.artist) – \(release.title)",
                        subtitle: [release.year, "\(release.label) \(release.catalogueNumber)".trimmingCharacters(in: .whitespaces)]
                            .filter { !$0.isEmpty }.joined(separator: " · ")) {
                    AsyncImage(url: release.thumbnail.flatMap(URL.init(string:))) { $0.resizable().scaledToFill() } placeholder: { Cover(image: nil) }
                } trailing: {
                    if ripping == release.id { ProgressView() }
                }
            }
            .tint(.primary)
            .disabled(ripping != nil)
        }
        .navigationTitle("Not ripped")
        .onChange(of: [library.collection.map(\.id), library.albums.compactMap(\.discogsId)], initial: true) { unripped = library.unripped }
        #if os(iOS)
        .searchable(text: $query)
        #endif
        .refreshable { await library.refreshCollection() }
        .toolbar {
            if library.refreshingCollection { ProgressView() }
        }
    }

    private func rip(_ release: Candidate) {
        ripping = release.id
        Task {
            if let album = await library.ripFromCollection(release) { path.append(.album(album.id)) }
            ripping = nil
        }
    }
}

/// Whether the album's Discogs release is in the user's collection, with a button to add it when not.
struct CollectionStatus: View {
    @Environment(Library.self) private var library
    let album: Album
    @State private var adding = false

    var body: some View {
        if library.refreshingCollection && !library.inCollection(album) {
            Label("Checking your Discogs collection…", systemImage: "hourglass").foregroundStyle(.secondary)
        } else if library.inCollection(album) {
            Label("In your Discogs collection", systemImage: "checkmark.circle").foregroundStyle(.secondary)
        } else {
            Button(adding ? "Adding…" : "Add to Discogs collection", systemImage: "plus.circle") {
                adding = true
                Task {
                    await library.addToCollection(album)
                    adding = false
                }
            }
            .disabled(adding)
        }
    }
}
