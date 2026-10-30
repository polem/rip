import AuthenticationServices
import SwiftUI

struct SettingsView: View {
    @Environment(Library.self) private var library
    @Environment(\.webAuthenticationSession) private var session
    @State private var connecting = false
    @State private var acoustidKey = ""

    var body: some View {
        @Bindable var library = library
        Form {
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
                Text("Submits the fingerprints of identified tracks as you. Your key is at acoustid.org/api-key.")
            }
        }
        .navigationTitle("Settings")
        .onAppear { acoustidKey = library.acoustidKey ?? "" }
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
