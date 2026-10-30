import SwiftUI

@main
struct RipApp: App {
    @State private var library = Library()

    var body: some Scene {
        WindowGroup {
            AlbumsView().environment(library)
        }
    }
}
