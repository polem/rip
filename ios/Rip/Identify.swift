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
    @State private var readingSleeve = false

    var body: some View {
        let title = reading > 0 ? "Reading…" : readingSleeve ? "Reading the sleeve…" : "Read photos of the sleeve"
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
                    library.change { try $0.applyPhotos(album: id, photos: [recognised]) }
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

/// A photo of the run-out groove read into the album's runout, which ranks the releases found, and the lines read.
struct RunoutPhoto: View {
    @Environment(Library.self) private var library
    let album: Album
    @State private var picked: PhotosPickerItem?
    @State private var camera = false
    @State private var reading = false

    var body: some View {
        if !album.runout.isEmpty {
            LabeledContent("Runout") {
                Text(album.runout.joined(separator: "\n")).font(.caption.monospaced()).multilineTextAlignment(.trailing)
            }
            .swipeActions { Button("Clear", role: .destructive) { library.change { try $0.clearRunout(album: album.id) } } }
        }
        PhotosPicker(selection: $picked, matching: .images) {
            Label(reading ? "Reading…" : "Read the runout", systemImage: "circle.dashed")
        }
        .disabled(reading)
        .onChange(of: picked) {
            if let item = picked { add { try await item.loadTransferable(type: Data.self) } }
            picked = nil
        }
        #if os(iOS)
        if UIImagePickerController.isSourceTypeAvailable(.camera) {
            Button("Photograph the runout", systemImage: "camera") { camera = true }
                .sheet(isPresented: $camera) {
                    Camera { jpeg in add { jpeg } }.ignoresSafeArea()
                }
        }
        #endif
    }

    private func add(_ photo: @escaping @Sendable () async throws -> Data?) {
        reading = true
        Task { [id = album.id] in
            do {
                if let photo = try await photo() {
                    // Etchings are codes, which language correction turns into words.
                    let recognised = try await Task.detached { try recognise(photo, correcting: false) }.value
                    library.change { try $0.applyRunout(album: id, photo: recognised) }
                }
            } catch {
                library.error = "\(error)"
            }
            reading = false
        }
    }
}

/// The photo's text, line by line with each one's height, and its EAN and UPC barcodes.
private func recognise(_ photo: Data, correcting: Bool = true) throws -> Photo {
    let text = VNRecognizeTextRequest()
    text.recognitionLevel = .accurate
    text.usesLanguageCorrection = correcting
    let barcodes = VNDetectBarcodesRequest()
    barcodes.symbologies = [.ean13, .upce]
    // Vision reads pixels as stored: a phone's photo is stored sideways, its EXIF orientation saying so.
    let properties = CGImageSourceCreateWithData(photo as CFData, nil).flatMap { CGImageSourceCopyPropertiesAtIndex($0, 0, nil) } as? [CFString: Any]
    let orientation = (properties?[kCGImagePropertyOrientation] as? UInt32).flatMap(CGImagePropertyOrientation.init) ?? .up
    try VNImageRequestHandler(data: photo, orientation: orientation).perform([text, barcodes])
    return Photo(lines: (text.results ?? []).compactMap { line in
                     line.topCandidates(1).first.map { Line(text: $0.string, height: Float(line.boundingBox.height)) }
                 },
                 barcodes: (barcodes.results ?? []).compactMap(\.payloadStringValue))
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
