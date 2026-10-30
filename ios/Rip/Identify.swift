import FoundationModels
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

    var body: some View {
        let readingSleeve = library.readingSleeve.contains(id)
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

    private func readSleeve() {
        Task {
            await library.readSleeve(id)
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
    func lines(correcting: Bool) throws -> [Line] {
        let text = VNRecognizeTextRequest()
        text.recognitionLevel = .accurate
        text.usesLanguageCorrection = correcting
        try VNImageRequestHandler(cgImage: image).perform([text])
        return (text.results ?? []).compactMap { line in
            line.topCandidates(1).first.map { Line(text: $0.string, height: Float(line.boundingBox.height)) }
        }
    }
    let barcodes = VNDetectBarcodesRequest()
    barcodes.symbologies = [.ean13, .upce]
    try VNImageRequestHandler(cgImage: image).perform([barcodes])
    var recognised = Photo(lines: try lines(correcting: true), barcodes: (barcodes.results ?? []).compactMap(\.payloadStringValue), kind: .other, file: nil)
    let round = try hasCircle(image)
    // Vision finds a rectangle around a round label too.
    recognised.kind = guessPhotoKind(photo: recognised, square: try !round && sleeve(in: image) != nil, round: round)
    if recognised.kind == .runout {
        // Etchings are codes, which language correction turns into words.
        recognised.lines = try lines(correcting: false)
    }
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

/// Releases found, best match first: picking one names the album and its tracks after it.
struct CandidatesSection: View {
    @Environment(Library.self) private var library
    let id: String
    let candidates: [Candidate]
    let applied: () -> Void
    @State private var applying = false
    /// The best match's reason, as the on-device language model words it.
    @State private var bestReason: String?

    var body: some View {
        Section(applying ? "Applying…" : "Releases") {
            if candidates.isEmpty {
                Text("Nothing found").foregroundStyle(.secondary)
            }
            ForEach(candidates, id: \.self) { candidate in
                let best = candidate == candidates.first && candidate.score > 0
                Button { apply(candidate) } label: { row(candidate, best: best) }
                    .tint(.primary)
                    .disabled(applying)
                    .listRowBackground(best ? Color.accentColor.opacity(0.12) : nil)
            }
        }
        .task(id: candidates.first) {
            bestReason = nil
            guard let best = candidates.first, best.score > 0, let album = library.album(id) else { return }
            bestReason = try? await modelReason(album: album, candidate: best)
        }
    }

    private func row(_ candidate: Candidate, best: Bool) -> some View {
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
                    Text([candidate.country, candidate.format, candidate.source == .discogs ? "Discogs" : "MusicBrainz"].filter { !$0.isEmpty }.joined(separator: " · "))
                }
                .font(.caption)
                .foregroundStyle(.secondary)
                let reason = best ? bestReason ?? candidate.reason : candidate.reason
                if !reason.isEmpty {
                    Label(reason, systemImage: best ? "star.fill" : "checkmark")
                        .font(.caption)
                        .foregroundStyle(best ? Color.accentColor : .secondary)
                }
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

/// Why the candidate matches the album, in one line the on-device language model words from what the core compared:
/// nil without Apple Intelligence. The score stays the core's.
private func modelReason(album: Album, candidate: Candidate) async throws -> String? {
    guard #available(iOS 26, macOS 26, *), SystemLanguageModel.default.availability == .available else { return nil }
    let session = LanguageModelSession(instructions: """
        You tell a record collector, in one short sentence, why a catalogue's release is likely the pressing they hold.
        Use only the facts given: never invent a detail nor judge beyond them.
        """)
    let facts = """
        Matching details: \(candidate.reason)
        Release: \(candidate.artist) – \(candidate.title), \(candidate.year), \(candidate.country), \(candidate.label) \(candidate.catalogueNumber), \(candidate.format)
        Its runout: \(candidate.runouts.joined(separator: " / "))
        The record's catalogue number: \(album.catalogueNumber); its runout: \(album.runout.joined(separator: " / "))
        """
    return try await session.respond(to: facts).content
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
