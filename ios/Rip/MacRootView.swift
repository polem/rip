#if os(macOS)
import SwiftUI
import UniformTypeIdentifiers

/// The window's sidebar selection and detail stack, which the menus act on too.
@MainActor @Observable final class MacShell {
    enum Section: String { case records, recording, collection, recent, albums, songs }

    private let library: Library
    private let recorder: Recorder
    var section = Section(rawValue: UserDefaults.standard.string(forKey: "section") ?? "") ?? .albums {
        didSet { UserDefaults.standard.set(section.rawValue, forKey: "section") }
    }
    var path: [Route] = []
    var query = ""
    /// Asked by the Search command, for the window to focus its field.
    var searching = false
    /// In the Records list.
    var selected: String?
    var deleting: Album?
    /// Asked by the Import Side command, for the record it was asked on.
    var choosingFile = false
    private(set) var importingInto: String?

    init(library: Library, recorder: Recorder) {
        (self.library, self.recorder) = (library, recorder)
    }

    func show(_ section: Section, _ path: [Route] = []) {
        self.section = section
        self.path = path
    }

    /// The record open, else the one selected in the list.
    var record: Album? {
        switch path.last {
        case .album(let id), .record(let id): library.album(id)
        default: section == .records && path.isEmpty ? selected.flatMap(library.album) : nil
        }
    }

    func canDelete(_ album: Album) -> Bool { recorder.album != album.id && library.exporting[album.id] == nil }

    /// Not without every side's take: records copied from another device come without them.
    func canExport(_ album: Album) -> Bool {
        !album.sides.isEmpty && canDelete(album)
            && album.sides.allSatisfy { FileManager.default.fileExists(atPath: library.file(album, $0.file).path(percentEncoded: false)) }
    }

    func newRecord() {
        if let album = library.create() { show(.records, [.album(album.id)]) }
    }

    /// One side at a time: the recording open goes first.
    func recordSide() {
        guard let id = recorder.album ?? record?.id else { return }
        show(.records, [.album(id), .record(id)])
    }

    var canRecord: Bool { recorder.album != nil || record != nil }

    func importSide() {
        importingInto = record?.id
        choosingFile = importingInto != nil
    }

    var canImport: Bool { recorder.album == nil && record != nil }

    func export() {
        if let record, canExport(record) { library.export(record.id) }
    }
}

struct MacCommands: Commands {
    let shell: MacShell
    let player: Player

    var body: some Commands {
        CommandGroup(replacing: .newItem) {
            Button("New Record") { shell.newRecord() }.keyboardShortcut("n")
            Button("Import Side…") { shell.importSide() }.keyboardShortcut("i").disabled(!shell.canImport)
        }
        ImportFromDevicesCommands()
        CommandGroup(after: .textEditing) {
            Button("Search") { shell.searching = true }.keyboardShortcut("f")
        }
        CommandMenu("Controls") {
            Button(player.playing ? "Pause" : "Play") { player.toggle() }
                .keyboardShortcut(.space, modifiers: [])
                .disabled(player.current == nil)
            Button("Next") { player.next() }.keyboardShortcut(.rightArrow)
            Button("Previous") { player.previous() }.keyboardShortcut(.leftArrow)
            Divider()
            Toggle("Shuffle", isOn: Binding(get: { player.shuffle }, set: { player.shuffle = $0 }))
            Picker("Repeat", selection: Binding(get: { player.repeatMode }, set: { player.repeatMode = $0 })) {
                Text("Off").tag(Player.Repeat.off)
                Text("All").tag(Player.Repeat.all)
                Text("One").tag(Player.Repeat.one)
            }
        }
        CommandMenu("Record") {
            let record = shell.record
            Button("Record Side") { shell.recordSide() }.keyboardShortcut("r").disabled(!shell.canRecord)
            Button("Export") { shell.export() }.keyboardShortcut("e").disabled(record.map { !shell.canExport($0) } ?? true)
            Divider()
            Button("Delete Record…") { shell.deleting = record }
                .keyboardShortcut(.delete)
                .disabled(record.map { !shell.canDelete($0) } ?? true)
        }
    }
}

/// Music's window: the sidebar's sections, their content with the pages opened from it, and the player floating at the bottom.
struct MacRootView: View {
    @Environment(MacShell.self) private var shell
    @Environment(Library.self) private var library
    @Environment(Recorder.self) private var recorder
    @Environment(Music.self) private var music
    @Environment(Player.self) private var player
    @FocusState private var searchFocused: Bool

    var body: some View {
        @Bindable var shell = shell
        NavigationSplitView {
            List(selection: Binding(get: { shell.section }, set: { if let section = $0 { shell.show(section) } })) {
                Section("Rip") {
                    Label("Records", systemImage: "opticaldisc").tag(MacShell.Section.records)
                    Label {
                        HStack {
                            Text("Recording")
                            Spacer()
                            if recorder.recording { Circle().fill(.red).frame(width: 8, height: 8) }
                        }
                    } icon: {
                        Image(systemName: "record.circle")
                    }
                    .tag(MacShell.Section.recording)
                    if library.discogsConnected {
                        Label("In Collection, Not Ripped", systemImage: "square.stack.3d.up")
                            .badge(library.unripped.count)
                            .tag(MacShell.Section.collection)
                    }
                }
                Section("Library") {
                    Label("Recently Ripped", systemImage: "clock").tag(MacShell.Section.recent)
                    Label("Albums", systemImage: "square.stack").tag(MacShell.Section.albums)
                    Label("Songs", systemImage: "music.note").tag(MacShell.Section.songs)
                }
            }
            .navigationSplitViewColumnWidth(min: 180, ideal: 220, max: 320)
        } detail: {
            NavigationStack(path: $shell.path) {
                content
                    .navigationDestination(for: Route.self) { route in
                        switch route {
                        case .album(let id): AlbumView(id: id)
                        case .record(let id): RecordView(id: id)
                        case .collection: CollectionView(path: $shell.path, query: shell.query)
                        case .music(let id):
                            if let album = music.albums.first(where: { $0.id == id }) { MusicAlbumView(album: album) }
                        }
                    }
            }
            // The stack sizes to its page otherwise, taking the player up from the window's bottom.
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .contentMargins(.bottom, 88, for: .scrollContent)
            .overlay(alignment: .bottom) { MacPlayer() }
        }
        .searchable(text: $shell.query, placement: .sidebar, prompt: "Search")
        .searchFocused($searchFocused)
        .onChange(of: shell.searching) {
            if shell.searching {
                searchFocused = true
                shell.searching = false
            }
        }
        // Lists and tables take Space before the menus do; text fields keep it, handling it first.
        .onKeyPress(.space) {
            guard player.current != nil else { return .ignored }
            player.toggle()
            return .handled
        }
        .formStyle(.grouped)
        .frame(minWidth: 1000, minHeight: 640)
        .confirmationDialog("Delete this record?", isPresented: Binding(get: { shell.deleting != nil }, set: { if !$0 { shell.deleting = nil } }),
                            titleVisibility: .visible, presenting: shell.deleting) { album in
            Button("Delete Record", role: .destructive) {
                if shell.path.contains(.album(album.id)) { shell.path = [] }
                library.delete(album)
            }
        } message: { _ in
            Text("Its recorded sides and photos are deleted. Exported tracks stay in your music folder.")
        }
        .fileImporter(isPresented: $shell.choosingFile, allowedContentTypes: [.audio]) { picked in
            if let id = shell.importingInto { recorder.importSide(picked, into: id) }
        }
        .libraryAlerts(library)
        .task(id: library.exporting.count) { await music.load(library) }
    }

    @ViewBuilder private var content: some View {
        let albums = music.albums.filter { shell.query.isEmpty || $0.title.localizedStandardContains(shell.query) || $0.artist.localizedStandardContains(shell.query) }
        switch shell.section {
        case .records: MacRecords()
        case .recording:
            if let id = recorder.album {
                RecordView(id: id)
            } else {
                ContentUnavailableView("Not Recording", systemImage: "record.circle", description: Text("Open a record and choose Record Side (⌘R)."))
            }
        case .collection: CollectionView(path: Bindable(shell).path, query: shell.query)
        case .recent: MacAlbumGrid(title: "Recently Ripped", albums: albums.sorted { $0.added > $1.added })
        case .albums: MacAlbumGrid(title: "Albums", albums: albums)
        case .songs: MacSongs()
        }
    }
}

private struct MacRecords: View {
    @Environment(MacShell.self) private var shell
    @Environment(Library.self) private var library
    @Environment(Recorder.self) private var recorder

    var body: some View {
        @Bindable var shell = shell
        let records = library.albums.filter {
            shell.query.isEmpty || $0.title.localizedStandardContains(shell.query) || $0.artist.localizedStandardContains(shell.query)
        }
        List(records, id: \.id, selection: $shell.selected) { album in
            SongRow(title: album.title.isEmpty ? "Untitled" : album.title, subtitle: album.artist.isEmpty ? "Unknown artist" : album.artist) {
                AsyncImage(url: library.cover(album)) { $0.resizable().scaledToFill() } placeholder: { Cover(image: nil) }
            } trailing: {
                state(album)
            }
        }
        .contextMenu(forSelectionType: String.self) { ids in
            if let album = ids.first.flatMap(library.album) {
                Button("Open") { shell.path.append(.album(album.id)) }
                Button("Export", systemImage: "square.and.arrow.down") { library.export(album.id) }.disabled(!shell.canExport(album))
                Divider()
                Button("Delete Record…", systemImage: "trash", role: .destructive) { shell.deleting = album }.disabled(!shell.canDelete(album))
            }
        } primaryAction: { ids in
            if let id = ids.first { shell.path.append(.album(id)) }
        }
        .onDeleteCommand {
            if let album = shell.selected.flatMap(library.album), shell.canDelete(album) { shell.deleting = album }
        }
        .navigationTitle("Records")
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button("New Record", systemImage: "plus") { shell.newRecord() }
            }
        }
        .overlay {
            if library.albums.isEmpty { ContentUnavailableView("No records yet", systemImage: "opticaldisc") }
        }
    }

    @ViewBuilder private func state(_ album: Album) -> some View {
        if let progress = library.exporting[album.id] {
            if progress.tracks.isEmpty {
                ProgressView().controlSize(.small)
            } else {
                ProgressView(value: progress.tracks.reduce(0, +) / Float(progress.tracks.count)).frame(width: 80)
            }
        } else if recorder.album == album.id, recorder.recording {
            Label("Recording", systemImage: "circle.fill").font(.footnote.weight(.semibold)).foregroundStyle(.red)
        } else if case .current = exportState(album: album) {
            Image(systemName: "checkmark.circle.fill").foregroundStyle(.tint).help("Exported")
        } else if !album.sides.isEmpty {
            Text(album.sides.count == 1 ? "1 side" : "\(album.sides.count) sides").font(.footnote).foregroundStyle(.secondary)
        }
    }
}

private struct MacAlbumGrid: View {
    let title: String
    let albums: [MusicAlbum]

    var body: some View {
        ScrollView {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 160, maximum: 220), spacing: 24)], alignment: .leading, spacing: 28) {
                ForEach(albums) { album in
                    NavigationLink(value: Route.music(album.id)) { AlbumTile(album: album) }
                        .buttonStyle(.plain)
                        .contextMenu { QueueMenu(songs: album.songs, album: album) }
                }
            }
            .padding(.horizontal, 32)
            .padding(.vertical, 24)
        }
        .background(Color.grouped)
        .navigationTitle(title)
        .overlay {
            if albums.isEmpty { ContentUnavailableView("No music yet", systemImage: "music.note", description: Text("Exported records show here.")) }
        }
    }
}

private struct MacSongs: View {
    @Environment(MacShell.self) private var shell
    @Environment(Music.self) private var music
    @Environment(Player.self) private var player
    @State private var order: [KeyPathComparator<Song>] = []
    @State private var selection = Set<Song.ID>()

    var body: some View {
        let query = shell.query
        let songs = music.albums.flatMap(\.songs)
            .filter { query.isEmpty || $0.title.localizedStandardContains(query) || $0.artist.localizedStandardContains(query) || $0.album.localizedStandardContains(query) }
            .sorted(using: order)
        let albums = Dictionary(music.albums.flatMap { album in album.songs.map { ($0.id, album) } }) { first, _ in first }
        Table(songs, selection: $selection, sortOrder: $order) {
            TableColumn("Title", value: \.title) { song in
                HStack(spacing: 8) {
                    if player.current == song {
                        Image(systemName: "speaker.wave.2.fill").frame(width: 24, height: 24)
                    } else {
                        Cover(image: albums[song.id]?.cover, radius: 4).frame(width: 24, height: 24)
                    }
                    Text(song.title)
                }
            }
            .width(min: 160, ideal: 260)
            TableColumn("Artist", value: \.artist)
            TableColumn("Album", value: \.album)
            TableColumn("Side", value: \.position).width(44)
            TableColumn("BPM", value: \.tempo) { song in
                Text(song.bpm.map { "\(Int($0.rounded()))" } ?? "").monospacedDigit().foregroundStyle(.secondary)
            }
            .width(44)
            TableColumn("Key", value: \.key) { song in Tempo(bpm: nil, key: song.key) }.width(48)
            TableColumn("Time", value: \.duration) { song in
                Text(minutes(song.duration)).monospacedDigit().foregroundStyle(.secondary)
            }
            .width(52)
        }
        .contextMenu(forSelectionType: Song.ID.self) { ids in
            let chosen = songs.filter { ids.contains($0.id) }
            QueueMenu(songs: chosen, album: chosen.count == 1 ? albums[chosen[0].id] : nil)
        } primaryAction: { ids in
            if let index = songs.firstIndex(where: { ids.contains($0.id) }) { player.play(songs, from: index) }
        }
        .navigationTitle("Songs")
        .overlay {
            if music.albums.isEmpty { ContentUnavailableView("No music yet", systemImage: "music.note", description: Text("Exported records show here.")) }
        }
    }
}

private extension Song {
    var tempo: Double { bpm ?? 0 }
}

private struct QueueMenu: View {
    @Environment(MacShell.self) private var shell
    @Environment(Library.self) private var library
    @Environment(Player.self) private var player
    let songs: [Song]
    let album: MusicAlbum?

    var body: some View {
        Button("Play", systemImage: "play") { player.play(songs) }
        Button("Play Next", systemImage: "text.line.first.and.arrowtriangle.forward") { player.enqueue(songs, next: true) }
        Button("Add to Queue", systemImage: "text.line.last.and.arrowtriangle.forward") { player.enqueue(songs, next: false) }
        if let album, let record = record(of: album) {
            Divider()
            Button("Show Record", systemImage: "opticaldisc") { shell.show(.records, [.album(record.id)]) }
        }
    }

    private func record(of album: MusicAlbum) -> Album? {
        library.albums.first { exportedArtist(artist: $0.artist) == album.artist && exportedTitle(title: $0.title) == album.title }
    }
}

/// The player as a Liquid Glass capsule over the content, like Music's on iOS 26: the song with its progress, the transport, the volume and the queue.
private struct MacPlayer: View {
    @Environment(Player.self) private var player
    @State private var queue = false
    @State private var hovered = false

    var body: some View {
        @Bindable var player = player
        let song = player.current
        HStack(spacing: 16) {
            HStack(spacing: 10) {
                if let song {
                    Cover(image: song.artwork.flatMap(Image.init(data:)), radius: 8).frame(width: 40, height: 40)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(song.title).font(.subheadline.weight(.semibold))
                        if hovered {
                            HStack {
                                Text(minutes(player.elapsed))
                                Spacer()
                                Text("−" + minutes(song.duration - player.elapsed))
                            }
                            .font(.caption2.weight(.medium))
                            .monospacedDigit()
                            .foregroundStyle(.secondary)
                        } else {
                            Text([song.artist, song.album].filter { !$0.isEmpty }.joined(separator: " — ")).font(.caption).foregroundStyle(.secondary)
                        }
                        Progress(duration: song.duration)
                    }
                    .lineLimit(1)
                } else {
                    Image(systemName: "opticaldisc").font(.title2).foregroundStyle(.tertiary).frame(width: 40, height: 40)
                    Text("Not Playing").font(.subheadline).foregroundStyle(.secondary)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .onHover { hovered = $0 }
            HStack(spacing: 18) {
                Button("Shuffle", systemImage: "shuffle") { player.shuffle.toggle() }
                    .foregroundStyle(player.shuffle ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
                Button("Previous", systemImage: "backward.fill") { player.previous() }
                Button(player.playing ? "Pause" : "Play", systemImage: player.playing ? "pause.fill" : "play.fill") { player.toggle() }
                    .font(.title)
                    .frame(width: 28)
                Button("Next", systemImage: "forward.fill") { player.next() }
                Button("Repeat", systemImage: player.repeatMode == .one ? "repeat.1" : "repeat") {
                    player.repeatMode = switch player.repeatMode { case .off: .all; case .all: .one; case .one: .off }
                }
                .foregroundStyle(player.repeatMode == .off ? AnyShapeStyle(.secondary) : AnyShapeStyle(.tint))
            }
            .font(.title3)
            .disabled(song == nil)
            HStack(spacing: 12) {
                Image(systemName: "speaker.fill").font(.caption).foregroundStyle(.secondary)
                Slider(value: $player.volume, in: 0...1).controlSize(.mini).frame(width: 80)
                Button("Playing Next", systemImage: "list.bullet") { queue.toggle() }
                    .popover(isPresented: $queue, arrowEdge: .top) { QueuePopover() }
            }
            .frame(maxWidth: .infinity, alignment: .trailing)
        }
        .labelStyle(.iconOnly)
        .buttonStyle(.borderless)
        .padding(.leading, 10)
        .padding(.trailing, 20)
        .frame(height: 60)
        .glass(in: Capsule())
        .padding(.horizontal, 20)
        .padding(.bottom, 14)
    }
}

/// A thin bar to click or drag through the song.
private struct Progress: View {
    @Environment(Player.self) private var player
    let duration: Double
    @State private var dragged: Double?

    var body: some View {
        GeometryReader { geometry in
            let fraction = min(max((dragged ?? player.elapsed) / max(duration, 1), 0), 1)
            ZStack(alignment: .leading) {
                Capsule().fill(.quaternary)
                Capsule().fill(.secondary).frame(width: geometry.size.width * fraction)
            }
            .frame(height: 3)
            .frame(maxHeight: .infinity)
            .contentShape(Rectangle())
            .gesture(DragGesture(minimumDistance: 0)
                .onChanged { dragged = min(max($0.location.x / geometry.size.width, 0), 1) * duration }
                .onEnded { _ in
                    if let dragged { player.seek(to: dragged) }
                    dragged = nil
                })
        }
        .frame(height: 6)
    }
}

private struct QueuePopover: View {
    @Environment(Player.self) private var player

    var body: some View {
        List {
            Section {
                ForEach(player.upcoming) { song in
                    SongRow(title: song.title, subtitle: [song.artist, song.position, minutes(song.duration)].filter { !$0.isEmpty }.joined(separator: " · ")) {
                        Cover(image: song.artwork.flatMap(Image.init(data:)))
                    } trailing: {
                        Tempo(bpm: song.bpm, key: song.key)
                    }
                }
                .onMove(perform: player.move)
                .onDelete(perform: player.remove)
            } header: {
                Text("Playing Next").font(.title3.bold()).foregroundStyle(Color.primary)
            }
        }
        .overlay {
            if player.upcoming.isEmpty { ContentUnavailableView("Nothing playing next", systemImage: "list.bullet") }
        }
        .frame(width: 380, height: 460)
    }
}
#endif
