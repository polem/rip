import AuthenticationServices
import SwiftUI
import UniformTypeIdentifiers

struct SettingsView: View {
    @Environment(Library.self) private var library
    @Environment(Recorder.self) private var recorder
    @Environment(\.webAuthenticationSession) private var session
    @State private var connecting = false
    @State private var acoustidKey = ""
    @State private var choosing: Library.Folder?
    @State private var importing = false

    var body: some View {
        @Bindable var library = library
        Form {
            Section {
                Stepper(library.stopAfterSilence == 0 ? "Never stop on silence" : "Stop after \(library.stopAfterSilence) s of silence",
                        value: $library.stopAfterSilence, in: 0...120, step: 5)
                Picker("Sample rate", selection: $library.sampleRate) {
                    Text("44.1 kHz").tag(44_100)
                    Text("48 kHz").tag(48_000)
                    Text("96 kHz").tag(96_000)
                    Text("Device's best (≤ 96 kHz)").tag(0)
                }
            } header: {
                Text("Recording")
            } footer: {
                Text("Once music was heard, a recording ends by itself after this long below −50 dB. The silence stays out of the last track. An input without the chosen rate records at the nearest it has, never resampled.")
            }
            Section {
                folder("Recordings folder", .recordings)
                folder("Exports folder", .exports)
            } header: {
                Text("Storage")
            } footer: {
                #if os(macOS)
                Text("By default in ~/Music/Rip. Albums recorded before a change stay in the folder they were recorded into.")
                #else
                Text("By default in Files › On My iPhone › Rip. Albums recorded before a change stay in the folder they were recorded into.")
                #endif
            }
            Section {
                Toggle("Search Discogs", isOn: $library.searchDiscogs)
                    .disabled(!library.discogsConnected)
                Toggle("Search MusicBrainz", isOn: $library.searchMusicBrainz)
            } header: {
                Text("Search")
            } footer: {
                Text("Searched after reading photos, and for suggestions while typing. Discogs once connected.")
            }
            Section {
                Toggle("Clean names", isOn: $library.cleanNames)
            } footer: {
                Text("Names read off photos in capitals are written in title case, with their versions in brackets: SILK'S ANTHEM OF LIFE becomes Silk's Anthem of Life. What you type stays as typed.")
            }
            Section {
                if library.discogsConnected {
                    Button("Disconnect", role: .destructive) { library.run { try library.setDiscogsToken(nil) } }
                } else {
                    Button(connecting ? "Connecting…" : "Connect") { Task { await connect() } }
                        .disabled(connecting)
                }
            } header: {
                Text("Discogs")
            } footer: {
                Text("Searches Discogs as you: with covers, and more searches a minute.")
            }
            Section {
                SecureField("User API key", text: $acoustidKey).onSubmit(saveAcoustidKey)
                Button("Save", action: saveAcoustidKey)
                    .disabled(acoustidKey.trimmingCharacters(in: .whitespaces) == library.acoustidKey ?? "")
            } header: {
                Text("AcoustID")
            } footer: {
                Text("Submits the fingerprints of identified tracks as you; left empty, the key built into the app is used. Your key is at acoustid.org/api-key.")
            }
        }
        .navigationTitle("Settings")
        .onAppear { acoustidKey = library.acoustidKey ?? "" }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.folder]) { result in
            guard let folder = choosing else { return }
            library.run { try library.choose(try result.get(), for: folder) }
        }
    }

    private func folder(_ title: String, _ folder: Library.Folder) -> some View {
        LabeledContent(title) {
            Button((folder == .recordings ? library.recordings : library.exports).lastPathComponent) {
                choosing = folder
                importing = true
            }
            if library.isChosen(folder) {
                Button("Default") { library.run { try library.choose(nil, for: folder) } }
            }
        }
        // Each button its own target: in a form row, a tap would trigger them all.
        .buttonStyle(.borderless)
        // Choosing one makes another ripper, which would leave the recording's behind.
        .disabled(recorder.recording)
    }

    private func saveAcoustidKey() {
        let key = acoustidKey.trimmingCharacters(in: .whitespaces)
        library.run { try library.setAcoustidKey(key.isEmpty ? nil : key) }
    }

    private func connect() async {
        connecting = true
        defer { connecting = false }
        guard let authorization = await library.detached({ try $0.discogsRequestToken(callback: "rip://discogs") }) else { return }
        let callback: URL
        do {
            callback = try await session.authenticate(using: URL(string: authorization.url)!, callbackURLScheme: "rip")
        } catch let error as ASWebAuthenticationSessionError where error.code == .canceledLogin {
            return
        } catch {
            library.error = "\(error)"
            return
        }
        let verifier = URLComponents(url: callback, resolvingAgainstBaseURL: false)?.queryItems?.first { $0.name == "oauth_verifier" }?.value ?? ""
        if let token = await library.detached({ try $0.discogsAccessToken(token: authorization.token, secret: authorization.secret, verifier: verifier) }) {
            library.run { try library.setDiscogsToken(token) }
        }
    }
}

/// Generic passwords of this app.
enum Keychain {
    static func read(_ account: String) -> String? {
        var query = query(account)
        query[kSecReturnData] = true
        var item: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &item) == errSecSuccess, let data = item as? Data else { return nil }
        return String(decoding: data, as: UTF8.self)
    }

    /// Replaces the account's password, or deletes it when `nil`.
    static func write(_ account: String, _ value: String?) throws {
        SecItemDelete(query(account) as CFDictionary)
        guard let value else { return }
        var query = query(account)
        query[kSecValueData] = Data(value.utf8)
        let status = SecItemAdd(query as CFDictionary, nil)
        guard status == errSecSuccess else { throw NSError(domain: NSOSStatusErrorDomain, code: Int(status)) }
    }

    private static func query(_ account: String) -> [CFString: Any] {
        [kSecClass: kSecClassGenericPassword, kSecAttrService: "dev.rip.Rip", kSecAttrAccount: account]
    }
}
