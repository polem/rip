import PhotosUI
import SwiftUI
import Vision

/// Reads the sleeve's and labels' photos into search criteria, searches the catalogues, and names the album after
/// the release picked.
struct IdentifyView: View {
    @Environment(Library.self) private var library
    @Environment(\.dismiss) private var dismiss
    let id: String
    @State private var picked: [PhotosPickerItem] = []
    @State private var camera = false
    @State private var texts: [String] = []
    @State private var barcodes: [String] = []
    @State private var reading = 0
    @State private var search = Criteria(barcode: nil, catalogueNumber: nil, label: nil, year: nil, artist: nil, title: nil)
    @State private var searching = false
    @State private var candidates: [Candidate]?

    var body: some View {
        Form {
            Section {
                PhotosPicker(selection: $picked, matching: .images) {
                    Label("Choose photos", systemImage: "photo.on.rectangle")
                }
                #if os(iOS)
                if UIImagePickerController.isSourceTypeAvailable(.camera) {
                    Button("Take a photo", systemImage: "camera") { camera = true }
                }
                #endif
            } header: {
                Text("Sleeve and labels")
            } footer: {
                Text(reading > 0 ? "Reading…" : "\(texts.count) photos read")
            }
            Section("Search") {
                field("Barcode", \.barcode)
                field("Catalogue number", \.catalogueNumber)
                field("Label", \.label)
                field("Year", \.year)
                field("Artist", \.artist)
                field("Title", \.title)
                Button(searching ? "Searching…" : "Search", systemImage: "magnifyingglass") { find() }
                    .disabled(searching)
            }
            if let candidates {
                CandidatesSection(id: id, candidates: candidates) { dismiss() }
            }
        }
        .navigationTitle("Identify")
        .onChange(of: picked) {
            for item in picked {
                read { try await item.loadTransferable(type: Data.self) }
            }
            picked = []
        }
        #if os(iOS)
        .sheet(isPresented: $camera) {
            Camera { jpeg in read { jpeg } }.ignoresSafeArea()
        }
        #endif
    }

    private func field(_ name: String, _ keyPath: WritableKeyPath<Criteria, String?>) -> some View {
        TextField(name, text: Binding(get: { search[keyPath: keyPath] ?? "" }, set: { search[keyPath: keyPath] = $0.isEmpty ? nil : $0 }))
    }

    private func read(_ photo: @escaping @Sendable () async throws -> Data?) {
        reading += 1
        Task {
            do {
                if let photo = try await photo() {
                    let (text, found) = try await Task.detached { try recognise(photo) }.value
                    texts.append(text)
                    barcodes += found
                    let read = criteria(texts: texts, barcodes: barcodes)
                    (search.barcode, search.catalogueNumber, search.year) = (read.barcode, read.catalogueNumber, read.year)
                }
            } catch {
                library.error = "\(error)"
            }
            reading -= 1
        }
    }

    private func find() {
        searching = true
        Task { [search] in
            candidates = await library.detached { try $0.search(criteria: search) }
            searching = false
        }
    }
}

/// The photo's text, its lines joined, and its EAN and UPC barcodes.
private func recognise(_ photo: Data) throws -> (String, [String]) {
    let text = VNRecognizeTextRequest()
    text.recognitionLevel = .accurate
    let barcodes = VNDetectBarcodesRequest()
    barcodes.symbologies = [.ean13, .upce]
    // Vision reads pixels as stored: a phone's photo is stored sideways, its EXIF orientation saying so.
    let properties = CGImageSourceCreateWithData(photo as CFData, nil).flatMap { CGImageSourceCopyPropertiesAtIndex($0, 0, nil) } as? [CFString: Any]
    let orientation = (properties?[kCGImagePropertyOrientation] as? UInt32).flatMap(CGImagePropertyOrientation.init) ?? .up
    try VNImageRequestHandler(data: photo, orientation: orientation).perform([text, barcodes])
    return ((text.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: "\n"),
            (barcodes.results ?? []).compactMap(\.payloadStringValue))
}

/// The releases holding a track, found by its sound.
struct SoundMatchView: View {
    @Environment(Library.self) private var library
    @Environment(\.dismiss) private var dismiss
    let id: String
    let side: Int
    let track: Int
    @State private var candidates: [Candidate]?

    var body: some View {
        Form {
            if let candidates {
                CandidatesSection(id: id, candidates: candidates) { dismiss() }
            } else {
                ProgressView("Fingerprinting…")
            }
        }
        .navigationTitle("Identify by sound")
        .task { [id, side, track] in
            candidates = await library.detached { try $0.identifyBySound(album: id, side: UInt32(side), track: UInt32(track)) }
            if candidates == nil { dismiss() }
        }
    }
}

/// Releases found: picking one names the album and its tracks after it.
struct CandidatesSection: View {
    @Environment(Library.self) private var library
    let id: String
    let candidates: [Candidate]
    let applied: () -> Void
    @State private var applying = false

    var body: some View {
        Section(applying ? "Applying…" : "Releases") {
            if candidates.isEmpty {
                Text("Nothing found").foregroundStyle(.secondary)
            }
            ForEach(candidates, id: \.self) { candidate in
                Button { apply(candidate) } label: { row(candidate) }
                    .tint(.primary)
                    .disabled(applying)
            }
        }
    }

    private func row(_ candidate: Candidate) -> some View {
        HStack {
            AsyncImage(url: candidate.thumbnail.flatMap(URL.init(string:))) { $0.resizable().scaledToFill() } placeholder: {
                Color.secondary.opacity(0.2)
            }
            .frame(width: 56, height: 56)
            .clipShape(.rect(cornerRadius: 4))
            VStack(alignment: .leading) {
                Text("\(candidate.artist) – \(candidate.title)").font(.headline)
                Group {
                    Text([candidate.year, candidate.label, candidate.catalogueNumber].filter { !$0.isEmpty }.joined(separator: " · "))
                    Text([candidate.format, candidate.source == .discogs ? "Discogs" : "MusicBrainz"].filter { !$0.isEmpty }.joined(separator: " · "))
                }
                .font(.caption)
                .foregroundStyle(.secondary)
            }
        }
    }

    private func apply(_ candidate: Candidate) {
        applying = true
        Task { [id] in
            await library.changeDetached { try $0.applyRelease(album: id, source: candidate.source, id: candidate.id) }
            applying = false
            applied()
        }
    }
}

#if os(iOS)
/// The camera, handing back its photo as a JPEG.
struct Camera: UIViewControllerRepresentable {
    @Environment(\.dismiss) private var dismiss
    let taken: (Data) -> Void

    func makeUIViewController(context: Context) -> UIImagePickerController {
        let picker = UIImagePickerController()
        picker.sourceType = .camera
        picker.delegate = context.coordinator
        return picker
    }

    func updateUIViewController(_ picker: UIImagePickerController, context: Context) {}

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    @MainActor final class Coordinator: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
        let camera: Camera

        init(_ camera: Camera) { self.camera = camera }

        func imagePickerController(_ picker: UIImagePickerController, didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]) {
            if let jpeg = (info[.originalImage] as? UIImage)?.jpegData(compressionQuality: 0.9) { camera.taken(jpeg) }
            camera.dismiss()
        }

        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) { camera.dismiss() }
    }
}
#endif
