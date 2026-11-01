import SwiftUI

@main
struct RipApp: App {
    @State private var library: Library
    @State private var recorder: Recorder
    @State private var music = Music()
    @State private var player: Player
    #if os(macOS)
    @State private var shell: MacShell
    #endif

    init() {
        let library = Library()
        let recorder = Recorder(library: library)
        _library = State(initialValue: library)
        _recorder = State(initialValue: recorder)
        _player = State(initialValue: Player(library: library))
        #if os(macOS)
        _shell = State(initialValue: MacShell(library: library, recorder: recorder))
        #endif
    }

    var body: some Scene {
        #if os(macOS)
        Window("Rip", id: "main") {
            environments(MacRootView().environment(shell))
        }
        .defaultSize(width: 1200, height: 800)
        .commands { MacCommands(shell: shell, player: player) }
        Settings {
            environments(SettingsView().formStyle(.grouped).frame(width: 520, height: 640))
        }
        #else
        WindowGroup {
            environments(RootView())
        }
        #endif
    }

    private func environments(_ content: some View) -> some View {
        content
            .environment(library)
            .environment(recorder)
            .environment(music)
            .environment(player)
            .fontDesign(.rounded)
    }
}

enum Route: Hashable {
    case album(String)
    case record(String)
    case collection
    /// An exported album, by `MusicAlbum.id`.
    case music(String)
}

extension View {
    func libraryAlerts(_ library: Library) -> some View {
        alert("Error", isPresented: Binding(get: { library.error != nil }, set: { if !$0 { library.error = nil } })) {
        } message: {
            Text(library.error ?? "")
        }
        .alert(library.notice ?? "", isPresented: Binding(get: { library.notice != nil }, set: { if !$0 { library.notice = nil } })) {}
    }
}

/// Records and the music library in tabs, with the recording's banner above and the player below each.
private struct RootView: View {
    enum Tab { case records, library }

    @Environment(Library.self) private var library
    @Environment(Recorder.self) private var recorder
    @Environment(Player.self) private var player
    @State private var tab = Tab.records
    @State private var records: [Route] = []
    @State private var nowPlaying = false

    var body: some View {
        tabs
        .sheet(isPresented: $nowPlaying) { NowPlayingView().presentationDragIndicator(.visible) }
        .libraryAlerts(library)
    }

    /// The player rides the tab bar where the system has an accessory for it.
    @ViewBuilder private var tabs: some View {
        let tabs = TabView(selection: $tab) {
            SwiftUI.Tab("Records", systemImage: "opticaldisc", value: .records) {
                docked(AlbumsView(path: $records))
            }
            SwiftUI.Tab("Library", systemImage: "music.note.list", value: .library) {
                docked(NavigationStack { LibraryView() })
            }
        }
        #if os(iOS)
        if #available(iOS 26.1, *) {
            tabs.tabViewBottomAccessory(isEnabled: player.current != nil) { MiniPlayer(floating: false) { nowPlaying = true } }
        } else {
            tabs
        }
        #else
        tabs
        #endif
    }

    private var accessory: Bool {
        #if os(iOS)
        if #available(iOS 26.1, *) { return true }
        #endif
        return false
    }

    private func docked(_ content: some View) -> some View {
        content
            .safeAreaInset(edge: .top, spacing: 0) { banner }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if !accessory { MiniPlayer(floating: true) { nowPlaying = true } }
            }
    }

    /// Back to the record screen from anywhere while its input is open.
    @ViewBuilder private var banner: some View {
        if let album = recorder.album, recorder.recording, !recorder.onScreen {
            Button {
                tab = .records
                records = recorder.importing != nil ? [.album(album)] : [.album(album), .record(album)]
            } label: {
                HStack(spacing: 8) {
                    if recorder.waiting {
                        Image(systemName: "hourglass")
                    } else {
                        Circle().fill(.tint).frame(width: 8, height: 8)
                    }
                    Text(bannerText)
                }
                .font(.subheadline.bold())
                .padding(.horizontal, 14)
                .frame(height: 32)
                .glass(in: Capsule())
            }
            .buttonStyle(.plain)
            .padding(.bottom, 8)
        }
    }

    private var bannerText: String {
        guard let status = recorder.status, !recorder.waiting else { return "Waiting for the record…" }
        if recorder.importing != nil {
            return "Importing side \(sideName(index: recorder.side))" + (recorder.imported.map { " · \(Int($0 * 100))%" } ?? "")
        }
        return "Recording side \(sideName(index: recorder.side)) · \(duration(frames: status.frames, rate: status.rate))"
    }
}
