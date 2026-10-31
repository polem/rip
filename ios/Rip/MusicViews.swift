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
                    VStack(alignment: .leading, spacing: 0) {
                        if !music.albums.isEmpty { home }
                    }
                    .padding(.bottom, 24)
                }
                .background(Color.grouped)
            } else {
                let found = { (text: String) in text.localizedStandardContains(query) }
                List {
                    Section("Albums") {
                        ForEach(music.albums.filter { found($0.title) || found($0.artist) }) { album in
                            NavigationLink(value: album.id) {
                                SongRow(title: album.title, subtitle: album.artist) { Cover(image: album.cover) } trailing: {}
                            }
                            .queueing(album.songs)
                        }
                    }
                    Section("Songs") {
                        ForEach(music.albums.flatMap { album in album.songs.filter { found($0.title) || found($0.artist) }.map { (album, $0) } }, id: \.1.id) { album, song in
                            Button {
                                player.play(album.songs, from: album.songs.firstIndex(of: song) ?? 0)
                            } label: {
                                SongRow(title: song.title, subtitle: "\(song.artist) · \(album.title)") { Cover(image: album.cover) } trailing: {
                                    Tempo(bpm: song.bpm, key: song.key)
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
        .minimizedSearch()
        .overlay {
            if music.albums.isEmpty {
                ContentUnavailableView("No music yet", systemImage: "music.note", description: Text("Exported records show here."))
            }
        }
        .task { await music.load(library.musicFolders) }
    }

    @ViewBuilder private var home: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 12) {
                ForEach(music.albums.sorted { $0.added > $1.added }.prefix(5)) { album in
                    NavigationLink(value: album.id) { RecentCard(album: album) }.buttonStyle(.plain).queueing(album.songs)
                }
            }
        }
        .contentMargins(.horizontal, 20, for: .scrollContent)
        .scrollClipDisabled()
        .padding(.top, 16)
        HStack {
            Text("Albums").font(.title3.bold())
            Spacer()
            NavigationLink("See All") { AlbumGrid() }.font(.subheadline.weight(.semibold))
        }
        .padding(.horizontal, 20)
        .padding(.top, 24)
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(alignment: .top, spacing: 12) {
                ForEach(music.albums) { album in
                    NavigationLink(value: album.id) { AlbumTile(album: album).frame(width: 112) }.buttonStyle(.plain).queueing(album.songs)
                }
            }
        }
        .contentMargins(.horizontal, 20, for: .scrollContent)
        .scrollClipDisabled()
        .padding(.top, 12)
        Text("Songs").font(.title3.bold()).padding(.horizontal, 20).padding(.top, 24)
        let songs = music.albums.flatMap { album in album.songs.enumerated().map { (album, $0.offset, $0.element) } }
        LazyVStack(spacing: 0) {
            ForEach(songs, id: \.2.id) { album, index, song in
                Button {
                    player.play(album.songs, from: index)
                } label: {
                    SongRow(title: song.title, subtitle: song.artist) { Cover(image: album.cover) } trailing: {
                        Tempo(bpm: song.bpm, key: song.key)
                    }
                    .overlay(alignment: .bottom) {
                        if song != songs.last?.2 { Divider().padding(.leading, 60) }
                    }
                }
                .buttonStyle(.plain)
                .queueing([song])
            }
        }
        .padding(.horizontal, 20)
        .padding(.top, 4)
    }
}

/// A recently exported album, as a big cover to open or play.
private struct RecentCard: View {
    @Environment(Player.self) private var player
    let album: MusicAlbum

    var body: some View {
        Cover(image: album.cover, radius: 20)
            .frame(width: 260, height: 260)
            .overlay {
                LinearGradient(colors: [.black.opacity(0.25), .clear, .black.opacity(0.6)], startPoint: .top, endPoint: .bottom)
                    .clipShape(.rect(cornerRadius: 20))
            }
            .overlay(alignment: .topLeading) {
                Text("JUST RIPPED").font(.caption.bold()).foregroundStyle(.white.opacity(0.8)).padding(16)
            }
            .overlay(alignment: .bottom) {
                HStack(alignment: .bottom, spacing: 12) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(album.title).font(.title3.bold())
                        Text([album.artist, album.year].filter { !$0.isEmpty }.joined(separator: " · ")).font(.subheadline).opacity(0.9)
                    }
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    Button("Play \(album.title)", systemImage: "play.fill") { player.play(album.songs) }
                        .labelStyle(.iconOnly)
                        .frame(width: 44, height: 44)
                        .background(.white.opacity(0.25), in: Circle())
                }
                .foregroundStyle(.white)
                .padding(16)
            }
            .shadow(color: .black.opacity(0.14), radius: 15, y: 12)
    }
}

private struct AlbumGrid: View {
    @Environment(Music.self) private var music

    var body: some View {
        ScrollView {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 16)], spacing: 20) {
                ForEach(music.albums) { album in
                    NavigationLink(value: album.id) { AlbumTile(album: album) }.buttonStyle(.plain).queueing(album.songs)
                }
            }
            .padding(20)
        }
        .background(Color.grouped)
        .navigationTitle("Albums")
    }
}

struct AlbumTile: View {
    @Environment(Player.self) private var player
    let album: MusicAlbum
    @State private var hovered = false

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Cover(image: album.cover, radius: 14).aspectRatio(1, contentMode: .fit).shadow(color: .black.opacity(0.06), radius: 7, y: 4)
                #if os(macOS)
                .overlay(alignment: .bottomLeading) {
                    if hovered {
                        Button("Play \(album.title)", systemImage: "play.fill") { player.play(album.songs) }
                            .labelStyle(.iconOnly)
                            .buttonStyle(.plain)
                            .foregroundStyle(.white)
                            .frame(width: 32, height: 32)
                            .background(.tint, in: Circle())
                            .padding(10)
                    }
                }
                .onHover { hovered = $0 }
                #endif
            Text(album.title).font(.subheadline.weight(.semibold)).lineLimit(1).padding(.top, 6)
            Text(album.artist).font(.footnote).foregroundStyle(.secondary).lineLimit(1)
        }
    }
}

struct Cover: View {
    let image: Image?
    var radius: CGFloat = 10

    var body: some View {
        Group {
            if let image {
                image.resizable().scaledToFill()
            } else {
                Image(systemName: "music.note").font(.title2).foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity).background(.quaternary)
            }
        }
        .clipShape(.rect(cornerRadius: radius))
    }
}

struct MusicAlbumView: View {
    @Environment(Player.self) private var player
    let album: MusicAlbum

    var body: some View {
        List {
            Group {
            #if os(macOS)
            HStack(alignment: .bottom, spacing: 24) {
                Cover(image: album.cover, radius: 20).frame(width: 220, height: 220).shadow(color: .black.opacity(0.14), radius: 15, y: 12)
                VStack(alignment: .leading, spacing: 4) {
                    Text(album.title).font(.largeTitle.bold()).lineLimit(2)
                    Text(album.artist).font(.title2).foregroundStyle(.tint)
                    if !album.year.isEmpty { Text(album.year).font(.subheadline).foregroundStyle(.secondary) }
                    buttons.padding(.top, 12)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .listRowInsets(EdgeInsets(top: 12, leading: 20, bottom: 0, trailing: 20))
            #else
            VStack(spacing: 8) {
                Cover(image: album.cover, radius: 20).frame(width: 240, height: 240).shadow(color: .black.opacity(0.14), radius: 15, y: 12)
                    .padding(.bottom, 8)
                Text(album.title).font(.title2.bold()).multilineTextAlignment(.center)
                Text(album.artist).font(.title3).foregroundStyle(.tint)
                if !album.year.isEmpty { Text(album.year).font(.subheadline).foregroundStyle(.secondary) }
                buttons.padding(.top, 8)
            }
            .frame(maxWidth: .infinity)
            #endif
            }
            .listRowSeparator(.hidden)
            .listRowBackground(Color.clear)
            .padding(.bottom, 16)
            ForEach(Array(album.songs.enumerated()), id: \.element.id) { index, song in
                Button {
                    player.play(album.songs, from: index)
                } label: {
                    HStack(spacing: 12) {
                        Text(song.number > 0 ? "\(song.number)" : "").foregroundStyle(.secondary).monospacedDigit().frame(width: 24, alignment: .leading)
                        Text(song.title).foregroundStyle(player.current == song ? Color.accentColor : .primary).lineLimit(1)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .alignmentGuide(.listRowSeparatorLeading) { $0[.leading] }
                        Tempo(bpm: song.bpm, key: song.key)
                        Text(minutes(song.duration)).font(.footnote).foregroundStyle(.secondary).monospacedDigit()
                    }
                    .frame(minHeight: 44)
                }
                .tint(.primary)
                .queueing([song])
                .listRowBackground(Color.clear)
                .listRowInsets(EdgeInsets(top: 0, leading: 20, bottom: 0, trailing: 20))
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .background(Color.grouped)
        .navigationTitle(album.title)
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
    }

    private var buttons: some View {
        HStack(spacing: 12) {
            Button("Play", systemImage: "play.fill") { player.play(album.songs) }
            Button("Shuffle", systemImage: "shuffle") { player.play(album.songs, from: Int.random(in: album.songs.indices), shuffled: true) }
        }
        .buttonStyle(.bordered)
        .controlSize(.large)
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

/// The song playing: a glass capsule docked above the tab bar, or the content of the tab bar's own accessory.
struct MiniPlayer: View {
    @Environment(Player.self) private var player
    let floating: Bool
    let open: () -> Void

    var body: some View {
        if let song = player.current {
            let row = HStack(spacing: 12) {
                Cover(image: song.artwork.flatMap(Image.init(data:)), radius: 20).frame(width: 40, height: 40)
                VStack(alignment: .leading, spacing: 0) {
                    Text(song.title).font(.subheadline.weight(.semibold))
                    Text(song.artist).font(.footnote).foregroundStyle(.secondary)
                }
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
                Button(player.playing ? "Pause" : "Play", systemImage: player.playing ? "pause.fill" : "play.fill") { player.toggle() }
                    .frame(width: 44, height: 44)
                Button("Next", systemImage: "forward.fill") { player.next() }
                    .frame(width: 44, height: 44)
            }
            .labelStyle(.iconOnly)
            .font(.title3)
            .tint(.primary)
            .padding(.leading, 8)
            .padding(.trailing, 6)
            .contentShape(Rectangle())
            .onTapGesture(perform: open)
            if floating {
                row.frame(height: 56).glass(in: Capsule()).padding(.horizontal, 20).padding(.bottom, 8)
            } else {
                row
            }
        }
    }
}

struct NowPlayingView: View {
    @Environment(Player.self) private var player
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Group {
                if let song = player.current {
                    List {
                        VStack(alignment: .leading, spacing: 0) {
                            Cover(image: song.artwork.flatMap(Image.init(data:)), radius: 20)
                                .aspectRatio(1, contentMode: .fit)
                                .shadow(color: .black.opacity(0.14), radius: 15, y: 12)
                            VStack(alignment: .leading, spacing: 4) {
                                Text(song.title).font(.title2.bold()).lineLimit(2)
                                HStack(spacing: 8) {
                                    Text([song.artist, song.position].filter { !$0.isEmpty }.joined(separator: " · ")).lineLimit(1)
                                    Spacer(minLength: 0)
                                    Tempo(bpm: song.bpm, key: song.key)
                                }
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                            }
                            .padding(.top, 24)
                            Scrubber(song: song).padding(.top, 16)
                        }
                        .listRowInsets(EdgeInsets(top: 16, leading: 20, bottom: 24, trailing: 20))
                        .listRowSeparator(.hidden)
                        .listRowBackground(Color.clear)
                        if !player.upcoming.isEmpty {
                            Section {
                                ForEach(player.upcoming) { song in
                                    SongRow(title: song.title, subtitle: [song.artist, song.position, minutes(song.duration)].filter { !$0.isEmpty }.joined(separator: " · ")) {
                                        Cover(image: song.artwork.flatMap(Image.init(data:)))
                                    } trailing: {
                                        Tempo(bpm: song.bpm, key: song.key)
                                    }
                                    .listRowInsets(EdgeInsets(top: 0, leading: 20, bottom: 0, trailing: 20))
                                    .listRowBackground(Color.clear)
                                }
                                .onMove(perform: player.move)
                                .onDelete(perform: player.remove)
                            } header: {
                                Text("Playing Next").font(.title3.bold()).foregroundStyle(Color.primary).textCase(nil)
                            }
                            .listSectionSeparator(.hidden)
                        }
                    }
                    .listStyle(.plain)
                    .scrollContentBackground(.hidden)
                    .safeAreaInset(edge: .bottom) { controls }
                    .toolbar {
                        ToolbarItem(placement: .principal) {
                            Text("FROM \(song.album.uppercased())").font(.footnote.weight(.semibold)).foregroundStyle(.secondary).lineLimit(1)
                        }
                    }
                } else {
                    ContentUnavailableView("Nothing playing", systemImage: "music.note")
                }
            }
            .background(Color.grouped)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close", systemImage: "chevron.down") { dismiss() }
                }
            }
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
        }
    }

    private var controls: some View {
        HStack {
            Button("Repeat", systemImage: player.repeatMode == .one ? "repeat.1" : "repeat") {
                player.repeatMode = switch player.repeatMode { case .off: .all; case .all: .one; case .one: .off }
            }
            .font(.title3)
            .foregroundStyle(player.repeatMode == .off ? AnyShapeStyle(.secondary) : AnyShapeStyle(.tint))
            .frame(width: 44, height: 44)
            .contentShape(Rectangle())
            Spacer()
            Button("Previous", systemImage: "backward.fill") { player.previous() }
                .font(.title)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
            Spacer()
            Button(player.playing ? "Pause" : "Play", systemImage: player.playing ? "pause.fill" : "play.fill") { player.toggle() }
                .font(.title2)
                .foregroundStyle(.white)
                .frame(width: 56, height: 56)
                .background(.tint, in: Circle())
                .shadow(color: .accentColor.opacity(0.25), radius: 6, y: 4)
            Spacer()
            Button("Next", systemImage: "forward.fill") { player.next() }
                .font(.title)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
            Spacer()
            Button("Shuffle", systemImage: "shuffle") { player.shuffle.toggle() }
                .font(.title3)
                .foregroundStyle(player.shuffle ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .labelStyle(.iconOnly)
        .buttonStyle(.plain)
        .padding(.horizontal, 12)
        .frame(height: 72)
        .glass(in: Capsule())
        .padding(.horizontal, 20)
    }
}

/// Its own view so that the elapsed time redraws only the slider.
private struct Scrubber: View {
    @Environment(Player.self) private var player
    let song: Song

    var body: some View {
        VStack(spacing: 8) {
            // Seeking as it moves: in a sheet's list, a drag drifting down is cancelled without ever ending the
            // slider's editing.
            Slider(value: Binding(get: { player.elapsed }, set: player.seek), in: 0...max(song.duration, 1))
            HStack {
                Text(minutes(player.elapsed))
                Spacer()
                Text("−" + minutes(song.duration - player.elapsed))
            }
            .font(.caption.weight(.semibold)).monospacedDigit().foregroundStyle(.secondary)
        }
    }
}

private extension View {
    @ViewBuilder func minimizedSearch() -> some View {
        #if os(iOS)
        if #available(iOS 26, *) {
            searchToolbarBehavior(.minimize)
        } else {
            self
        }
        #else
        self
        #endif
    }
}
