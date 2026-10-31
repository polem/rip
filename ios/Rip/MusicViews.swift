import SwiftUI

struct LibraryView: View {
    @Environment(Library.self) private var library
    @Environment(Music.self) private var music
    @Environment(Player.self) private var player
    @State private var query = ""

    var body: some View {
        Group {
            if query.isEmpty {
                ScrollView {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 16)], spacing: 20) {
                        ForEach(music.albums) { album in
                            NavigationLink(value: album.id) { AlbumTile(album: album) }.buttonStyle(.plain).queueing(album.songs)
                        }
                    }
                    .padding()
                }
            } else {
                let found = { (text: String) in text.localizedStandardContains(query) }
                List {
                    Section("Albums") {
                        ForEach(music.albums.filter { found($0.title) || found($0.artist) }) { album in
                            NavigationLink(value: album.id) {
                                HStack {
                                    Cover(image: album.cover).frame(width: 44, height: 44)
                                    VStack(alignment: .leading) {
                                        Text(album.title)
                                        Text(album.artist).font(.subheadline).foregroundStyle(.secondary)
                                    }
                                }
                            }
                            .queueing(album.songs)
                        }
                    }
                    Section("Songs") {
                        ForEach(music.albums.flatMap { album in album.songs.filter { found($0.title) || found($0.artist) }.map { (album, $0) } }, id: \.1.id) { album, song in
                            Button {
                                player.play(album.songs, from: album.songs.firstIndex(of: song) ?? 0)
                            } label: {
                                VStack(alignment: .leading) {
                                    Text(song.title)
                                    Text("\(song.artist) · \(album.title)").font(.subheadline).foregroundStyle(.secondary)
                                }
                            }
                            .tint(.primary)
                            .queueing([song])
                        }
                    }
                }
            }
        }
        .navigationTitle("Library")
        .navigationDestination(for: String.self) { id in
            if let album = music.albums.first(where: { $0.id == id }) { MusicAlbumView(album: album) }
        }
        .searchable(text: $query, prompt: "Artists, albums, songs")
        .overlay {
            if music.albums.isEmpty {
                ContentUnavailableView("No music yet", systemImage: "music.note", description: Text("Exported records show here."))
            }
        }
        .task { await music.load(library.musicFolders) }
    }
}

private struct AlbumTile: View {
    let album: MusicAlbum

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Cover(image: album.cover).aspectRatio(1, contentMode: .fit)
            Text(album.title).font(.subheadline).lineLimit(1)
            Text(album.artist).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
        }
    }
}

struct Cover: View {
    let image: Image?

    var body: some View {
        Group {
            if let image {
                image.resizable().scaledToFill()
            } else {
                Image(systemName: "music.note").font(.largeTitle).foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity).background(.quaternary)
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 6))
    }
}

struct MusicAlbumView: View {
    @Environment(Player.self) private var player
    let album: MusicAlbum

    var body: some View {
        List {
            VStack(spacing: 8) {
                Cover(image: album.cover).frame(width: 240, height: 240).shadow(radius: 8)
                Text(album.title).font(.title2.bold()).multilineTextAlignment(.center)
                Text(album.artist).font(.title3).foregroundStyle(.tint)
                if !album.year.isEmpty { Text(album.year).font(.subheadline).foregroundStyle(.secondary) }
                HStack {
                    Button("Play", systemImage: "play.fill") { player.play(album.songs) }
                    Button("Shuffle", systemImage: "shuffle") { player.play(album.songs, from: Int.random(in: album.songs.indices), shuffled: true) }
                }
                .buttonStyle(.bordered)
                .padding(.top, 4)
            }
            .frame(maxWidth: .infinity)
            .listRowSeparator(.hidden)
            ForEach(Array(album.songs.enumerated()), id: \.element.id) { index, song in
                Button {
                    player.play(album.songs, from: index)
                } label: {
                    HStack {
                        Text(song.number > 0 ? "\(song.number)" : "").foregroundStyle(.secondary).monospacedDigit().frame(width: 28, alignment: .leading)
                        Text(song.title).foregroundStyle(player.current == song ? Color.accentColor : .primary)
                        Spacer()
                        Text(minutes(song.duration)).foregroundStyle(.secondary).monospacedDigit()
                    }
                }
                .tint(.primary)
                .queueing([song])
            }
        }
        .listStyle(.plain)
        .navigationTitle(album.title)
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
    }
}

extension View {
    /// Play Next and Add to Queue for `songs`, held down or swiped.
    func queueing(_ songs: [Song]) -> some View { modifier(Queueing(songs: songs)) }
}

private struct Queueing: ViewModifier {
    @Environment(Player.self) private var player
    let songs: [Song]

    func body(content: Content) -> some View {
        content
            .contextMenu {
                playNext
                addToQueue
            }
            .swipeActions(edge: .leading) { playNext.tint(.indigo) }
            .swipeActions(edge: .trailing) { addToQueue.tint(.orange) }
    }

    private var playNext: some View {
        Button("Play Next", systemImage: "text.line.first.and.arrowtriangle.forward") { player.enqueue(songs, next: true) }
    }

    private var addToQueue: some View {
        Button("Add to Queue", systemImage: "text.line.last.and.arrowtriangle.forward") { player.enqueue(songs, next: false) }
    }
}

/// The song playing, docked above the tab bar.
struct MiniPlayer: View {
    @Environment(Player.self) private var player
    let open: () -> Void

    var body: some View {
        if let song = player.current {
            HStack(spacing: 12) {
                Cover(image: song.artwork.flatMap(Image.init(data:))).frame(width: 40, height: 40)
                Text(song.title).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                Button(player.playing ? "Pause" : "Play", systemImage: player.playing ? "pause.fill" : "play.fill") { player.toggle() }
                Button("Next", systemImage: "forward.fill") { player.next() }
            }
            .labelStyle(.iconOnly)
            .font(.title3)
            .tint(.primary)
            .padding(8)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12))
            .padding(.horizontal, 8)
            .padding(.bottom, 4)
            .contentShape(Rectangle())
            .onTapGesture(perform: open)
        }
    }
}

struct NowPlayingView: View {
    @Environment(Player.self) private var player

    var body: some View {
        @Bindable var player = player
        if let song = player.current {
            List {
                VStack(spacing: 16) {
                    Cover(image: song.artwork.flatMap(Image.init(data:))).aspectRatio(1, contentMode: .fit).frame(maxWidth: 320).shadow(radius: 12)
                    VStack(spacing: 2) {
                        Text(song.title).font(.title3.bold()).lineLimit(2).multilineTextAlignment(.center)
                        Text(song.artist).foregroundStyle(.secondary)
                    }
                    VStack(spacing: 0) {
                        // Seeking as it moves: in a sheet's list, a drag drifting down is cancelled without ever
                        // ending the slider's editing.
                        Slider(value: Binding(get: { player.elapsed }, set: player.seek), in: 0...max(song.duration, 1))
                        HStack {
                            Text(minutes(player.elapsed))
                            Spacer()
                            Text("−" + minutes(song.duration - player.elapsed))
                        }
                        .font(.caption).monospacedDigit().foregroundStyle(.secondary)
                    }
                    HStack {
                        Toggle("Shuffle", systemImage: "shuffle", isOn: $player.shuffle).toggleStyle(.button)
                            .foregroundStyle(player.shuffle ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
                        Spacer()
                        Button("Previous", systemImage: "backward.fill") { player.previous() }
                        Spacer()
                        Button(player.playing ? "Pause" : "Play", systemImage: player.playing ? "pause.fill" : "play.fill") { player.toggle() }
                            .font(.largeTitle)
                        Spacer()
                        Button("Next", systemImage: "forward.fill") { player.next() }
                        Spacer()
                        Button("Repeat", systemImage: player.repeatMode == .one ? "repeat.1" : "repeat") {
                            player.repeatMode = switch player.repeatMode { case .off: .all; case .all: .one; case .one: .off }
                        }
                        .foregroundStyle(player.repeatMode == .off ? AnyShapeStyle(.secondary) : AnyShapeStyle(.tint))
                    }
                    .labelStyle(.iconOnly)
                    .font(.title2)
                    .buttonStyle(.borderless)
                }
                .padding(.vertical)
                .listRowSeparator(.hidden)
                if !player.upcoming.isEmpty {
                    Section("Playing next") {
                        ForEach(player.upcoming) { song in
                            VStack(alignment: .leading) {
                                Text(song.title)
                                Text(song.artist).font(.subheadline).foregroundStyle(.secondary)
                            }
                        }
                        .onMove(perform: player.move)
                        .onDelete(perform: player.remove)
                    }
                }
            }
            .listStyle(.plain)
        } else {
            ContentUnavailableView("Nothing playing", systemImage: "music.note")
        }
    }
}
