import PhotosUI
import SwiftUI
import Vision

/// Buttons reading photos of the sleeve and labels into the album, then all its photos together: `read` comes once
/// they are.
struct SleevePhotos: View {
    @Environment(Library.self) private var library
    let id: String
    let read: () -> Void
    @State private var picked: [PhotosPickerItem] = []
    @State private var camera = false
    @State private var reading = 0
    @State private var readingSleeve = false

    var body: some View {
        let title = reading > 0 ? "Reading…" : readingSleeve ? "Reading the sleeve…" : "Read photos of the sleeve"
        if let album = library.album(id), !album.photos.isEmpty {
            PhotoStrip(album: album) { readSleeve() }
        }
        PhotosPicker(selection: $picked, matching: .images) {
            Label(title, systemImage: "text.viewfinder")
        }
        .disabled(reading > 0 || readingSleeve)
        .onChange(of: picked) {
            for item in picked {
                add { try await item.loadTransferable(type: Data.self) }
            }
            picked = []
        }
        #if os(iOS)
        if UIImagePickerController.isSourceTypeAvailable(.camera) {
            Button("Take a photo", systemImage: "camera") { camera = true }
                .sheet(isPresented: $camera) {
                    Camera { jpeg in add { jpeg } }.ignoresSafeArea()
                }
        }
        #endif
        if library.album(id)?.photos.isEmpty == false {
            Button("Read the photos again", systemImage: "arrow.clockwise") { readSleeve() }
                .disabled(reading > 0 || readingSleeve)
        }
    }

    private func add(_ photo: @escaping @Sendable () async throws -> Data?) {
        reading += 1
        Task { [id] in
            do {
                if let photo = try await photo() {
                    let recognised = try await Task.detached { try recognise(photo) }.value
                    library.change { try $0.addPhoto(album: id, photo: recognised.photo, jpeg: recognised.jpeg) }
                    if let cover = recognised.cover, let added = library.album(id)?.photos.count {
                        library.change { try $0.photoCover(album: id, photo: UInt32(added - 1), jpeg: cover) }
                    }
                }
            } catch {
                library.error = "\(error)"
            }
            reading -= 1
            if reading == 0 { readSleeve() }
        }
    }

    /// With the on-device language model when there is one, else with the core's heuristics.
    private func readSleeve() {
        readingSleeve = true
        Task { [id] in
            do {
                let photos = library.album(id)?.photos ?? []
                let reading = try await Task.detached { try await modelReading(photos) }.value
                await library.changeDetached { ripper in
                    try reading.map { try ripper.applyReading(album: id, reading: $0) } ?? ripper.applyPhotos(album: id, photos: [])
                }
            } catch {
                library.error = "\(error)"
            }
            readingSleeve = false
            read()
        }
    }
}

/// The photo's text, line by line with each one's height, its EAN and UPC barcodes and what it shows; the photo to
/// keep, and the sleeve's front cropped out of it when it is one.
private func recognise(_ photo: Data) throws -> (photo: Photo, jpeg: Data, cover: Data?) {
    guard let image = upright(photo, size: 4096), let kept = upright(photo, size: 2048).flatMap({ jpeg(CIImage(cgImage: $0)) }) else {
        throw CocoaError(.fileReadCorruptFile)
    }
    let text = VNRecognizeTextRequest()
    text.recognitionLevel = .accurate
    let barcodes = VNDetectBarcodesRequest()
    barcodes.symbologies = [.ean13, .upce]
    try VNImageRequestHandler(cgImage: image).perform([text, barcodes])
    var recognised = Photo(lines: (text.results ?? []).compactMap { line in
                               line.topCandidates(1).first.map { Line(text: $0.string, height: Float(line.boundingBox.height)) }
                           },
                           barcodes: (barcodes.results ?? []).compactMap(\.payloadStringValue), kind: .other, file: nil)
    let round = try hasCircle(image)
    // Vision finds a rectangle around a round label too.
    recognised.kind = guessPhotoKind(photo: recognised, square: try !round && sleeve(in: image) != nil, round: round)
    return (recognised, kept, recognised.kind == .front ? try sleeveCover(CIImage(cgImage: image)) : nil)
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
