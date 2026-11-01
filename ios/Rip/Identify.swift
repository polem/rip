import FoundationModels
import PhotosUI
import SwiftUI
import Vision

/// Photos of the sleeve and labels, taken or picked, each read into the album once the user confirmed what it shows,
/// then all its photos together: `read` comes once they are. `prominent` leads with taking one.
struct SleevePhotos: View {
    @Environment(Library.self) private var library
    let id: String
    let prominent: Bool
    let read: () -> Void
    @State private var picked: [PhotosPickerItem] = []
    @State private var choosing = false
    @State private var camera = false
    @State private var fromIPhone = false
    @State private var reading = 0
    @State private var pending: [PendingPhoto] = []

    var body: some View {
        let busy = reading > 0 || library.readingSleeve.contains(id)
        let title = reading > 0 ? "Reading…" : busy ? "Reading the sleeve…" : nil
        let photos = library.album(id)?.photos ?? []
        if let album = library.album(id), !photos.isEmpty {
            PhotoStrip(album: album) { readSleeve() }
        }
        Group {
            if prominent {
                Button { if hasCamera { camera = true } else { choosing = true } } label: {
                    Label(title ?? "Photograph the sleeve", systemImage: "camera").frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                #if os(macOS)
                IPhoneButton { fromIPhone = true }
                #endif
            } else {
                Menu {
                    if hasCamera { Button("Take a photo", systemImage: "camera") { camera = true } }
                    Button("Choose from library", systemImage: "photo.on.rectangle") { choosing = true }
                    #if os(macOS)
                    Section("iPhone") {
                        IPhoneButton { fromIPhone = true }
                    }
                    #endif
                } label: {
                    Label(title ?? "Add a photo", systemImage: "plus")
                }
            }
        }
        .disabled(busy)
        .photosPicker(isPresented: $choosing, selection: $picked, matching: .images)
        .onChange(of: picked) {
            for item in picked {
                add { try await item.loadTransferable(type: Data.self) }
            }
            picked = []
        }
        .confirmingPhotos($pending) { save($0) }
        #if os(iOS)
        .sheet(isPresented: $camera) {
            Camera { jpeg in add { jpeg } }.ignoresSafeArea()
        }
        #else
        .importingFromIPhone { data in add { data } }
        .takingPhotoWithIPhone($fromIPhone) { data in add { data } }
        #endif
        if prominent && hasCamera {
            Button("Choose from library", systemImage: "photo.on.rectangle") { choosing = true }
                .disabled(busy)
        }
        if !photos.isEmpty {
            Button("Read the photos again", systemImage: "arrow.clockwise") { readSleeve() }
                .disabled(busy)
        }
    }

    private var hasCamera: Bool {
        #if os(iOS)
        UIImagePickerController.isSourceTypeAvailable(.camera)
        #else
        false
        #endif
    }

    private func add(_ photo: @escaping @Sendable () async throws -> Data?) {
        reading += 1
        Task {
            do {
                if let photo = try await photo() {
                    pending.append(try await Task.detached { try recognise(photo) }.value)
                }
            } catch {
                library.error = "\(error)"
            }
            reading -= 1
        }
    }

    private func save(_ photo: PendingPhoto) {
        Task {
            await keep(photo, in: id, library: library)
            readSleeve()
        }
    }

    private func readSleeve() {
        Task {
            await library.readSleeve(id)
            read()
        }
    }
}

/// Keeps a confirmed photo in album `id`, cropped as what it shows.
@MainActor private func keep(_ pending: PendingPhoto, in id: String, library: Library) async {
    library.change { try $0.addPhoto(album: id, photo: pending.photo, jpeg: pending.jpeg) }
    guard let added = library.album(id)?.photos.count else { return }
    await crop(UInt32(added - 1), of: pending.photo.kind, in: id, library: library) { [jpeg = pending.jpeg] in CIImage(data: jpeg) }
}

/// A photo taken or picked, its text read and what it shows guessed, waiting for the user to confirm it.
struct PendingPhoto: Identifiable {
    let id = UUID()
    var photo: Photo
    let jpeg: Data
}

extension View {
    /// Asks, photo after photo, to confirm what each pending one shows: `save` gets those confirmed.
    func confirmingPhotos(_ pending: Binding<[PendingPhoto]>, save: @escaping (PendingPhoto) -> Void) -> some View {
        sheet(item: Binding(get: { pending.wrappedValue.first }, set: { if $0 == nil, !pending.wrappedValue.isEmpty { pending.wrappedValue.removeFirst() } })) {
            ConfirmPhoto(pending: $0, save: save)
        }
    }
}

/// The photo with what it likely shows chosen, for the user to change: a front or back sleeve, or which side's label.
private struct ConfirmPhoto: View {
    @Environment(\.dismiss) private var dismiss
    let pending: PendingPhoto
    let save: (PendingPhoto) -> Void
    @State private var kind: Kind
    @State private var side: String?

    enum Kind: String, CaseIterable {
        case front = "Front sleeve", back = "Back sleeve", label = "Label", runout = "Run-out", other = "Other"
    }

    init(pending: PendingPhoto, save: @escaping (PendingPhoto) -> Void) {
        (self.pending, self.save) = (pending, save)
        let (kind, side): (Kind, String?) = switch pending.photo.kind {
        case .front: (.front, nil)
        case .back: (.back, nil)
        case .label(let side): (.label, side)
        case .runout: (.runout, nil)
        case .other: (.other, nil)
        }
        (_kind, _side) = (State(initialValue: kind), State(initialValue: side))
    }

    var body: some View {
        NavigationStack {
            Form {
                picture.resizable().scaledToFit().frame(maxHeight: 280).frame(maxWidth: .infinity)
                Picker("Shows", selection: $kind) {
                    ForEach(Kind.allCases, id: \.self) { Text($0.rawValue) }
                }
                if kind == .label {
                    Picker("Side", selection: $side) {
                        Text("Unknown").tag(String?.none)
                        ForEach(0..<26, id: \.self) { Text(sideName(index: UInt32($0))).tag(String?.some(sideName(index: UInt32($0)))) }
                    }
                }
            }
            .navigationTitle("What is this photo?")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        var confirmed = pending
                        confirmed.photo.kind = switch kind {
                        case .front: .front
                        case .back: .back
                        case .label: .label(side: side)
                        case .runout: .runout
                        case .other: .other
                        }
                        save(confirmed)
                        dismiss()
                    }
                }
            }
        }
    }

    private var picture: Image {
        #if os(iOS)
        UIImage(data: pending.jpeg).map(Image.init(uiImage:)) ?? Image(systemName: "photo")
        #else
        NSImage(data: pending.jpeg).map(Image.init(nsImage:)) ?? Image(systemName: "photo")
        #endif
    }
}

/// Before side `side` is recorded, a photo of its label, unless the tracklist places tracks on it already: read at once
/// as that side's once confirmed, for its tracks to be named while recorded. `reading` until the album holds its reading.
struct LabelPhoto: View {
    @Environment(Library.self) private var library
    let id: String
    let side: String
    @Binding var reading: Bool
    @State private var picked: PhotosPickerItem?
    @State private var camera = false
    @State private var fromIPhone = false
    @State private var skipped = false
    @State private var pending: [PendingPhoto] = []
    @State private var saving = false

    var body: some View {
        if !skipped, let album = library.album(id), !album.photos.contains(where: { $0.kind == .label(side: side) }),
           (try? library.ripper.nextSideListed(album: id)) == false {
            // Read here: the picker's label is built off the main actor.
            let pick = reading ? "Reading…" : "Pick a photo"
            Section {
                PhotosPicker(selection: $picked, matching: .images) {
                    Label(pick, systemImage: "photo")
                }
                .onChange(of: picked) {
                    if let item = picked { add { try await item.loadTransferable(type: Data.self) } }
                    picked = nil
                }
                #if os(iOS)
                if UIImagePickerController.isSourceTypeAvailable(.camera) {
                    Button("Take a photo", systemImage: "camera") { camera = true }
                        .sheet(isPresented: $camera) {
                            Camera { jpeg in add { jpeg } }.ignoresSafeArea()
                        }
                }
                #else
                IPhoneButton { fromIPhone = true }
                #endif
                Button("Skip", systemImage: "forward") { skipped = true }
            } header: {
                Text("Photograph side \(side)'s label")
            } footer: {
                Text("Its titles name the tracks as they are recorded.")
            }
            .disabled(reading)
            .confirmingPhotos($pending) { save($0) }
            #if os(macOS)
            .importingFromIPhone { data in add { data } }
            .takingPhotoWithIPhone($fromIPhone) { data in add { data } }
            #endif
            .onChange(of: pending.isEmpty) { if pending.isEmpty, reading, !saving { reading = false } }
        }
    }

    private func add(_ photo: @escaping @Sendable () async throws -> Data?) {
        reading = true
        Task { [side] in
            do {
                if let photo = try await photo() {
                    pending.append(try await Task.detached { try recognise(photo, kind: .label(side: side)) }.value)
                    return
                }
            } catch {
                library.error = "\(error)"
            }
            reading = false
        }
    }

    private func save(_ photo: PendingPhoto) {
        saving = true
        Task {
            await keep(photo, in: id, library: library)
            await library.readSleeve(id)
            saving = false
            reading = false
        }
    }
}

/// The photo's text, line by line with each one's height, its EAN and UPC barcodes and what it likely shows, `kind`
/// when known; and the photo to keep.
private func recognise(_ photo: Data, kind: PhotoKind? = nil) throws -> PendingPhoto {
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
    var recognised = Photo(lines: try lines(correcting: true), barcodes: (barcodes.results ?? []).compactMap(\.payloadStringValue), kind: .other, file: nil, crop: nil)
    if let kind {
        recognised.kind = kind
        return PendingPhoto(photo: recognised, jpeg: kept)
    }
    let round = try hasCircle(image)
    // Vision finds a rectangle around a round label too.
    recognised.kind = guessPhotoKind(photo: recognised, square: try !round && sleeve(in: image) != nil, round: round)
    if recognised.kind == .runout {
        // Etchings are codes, which language correction turns into words.
        recognised.lines = try lines(correcting: false)
    }
    return PendingPhoto(photo: recognised, jpeg: kept)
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
            .clipShape(.rect(cornerRadius: 10))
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
#else
/// A photo from a nearby iPhone's Continuity Camera.
private struct DevicePhoto: Transferable {
    let data: Data

    static var transferRepresentation: some TransferRepresentation {
        DataRepresentation(importedContentType: .image) { DevicePhoto(data: $0) }
    }
}

extension View {
    /// Hands `taken` the photos a nearby iPhone sends, from File ▸ Import from iPhone and from `IPhoneButton`.
    func importingFromIPhone(taken: @escaping (Data) -> Void) -> some View {
        importableFromServices(for: DevicePhoto.self) { photos in
            photos.forEach { taken($0.data) }
            return !photos.isEmpty
        }
    }
}

struct IPhoneButton: View {
    let action: () -> Void

    var body: some View {
        Button("Take Photo with iPhone…", systemImage: "iphone", action: action)
    }
}

extension View {
    /// Takes a photo with a nearby iPhone when `active`, handing it to `taken`.
    func takingPhotoWithIPhone(_ active: Binding<Bool>, taken: @escaping (Data) -> Void) -> some View {
        background(IPhoneCamera(active: active, taken: taken))
    }
}

/// Runs the menu bar's Import from iPhone ▸ Take Photo, the one menu Continuity Camera fills, as the services requestor
/// its photo comes back to.
private struct IPhoneCamera: NSViewRepresentable {
    @Binding var active: Bool
    let taken: (Data) -> Void

    func makeNSView(context: Context) -> Requestor { Requestor() }

    func updateNSView(_ view: Requestor, context: Context) {
        view.taken = taken
        guard active else { return }
        DispatchQueue.main.async {
            active = false
            guard let devices = NSApp.mainMenu?.items.compactMap(\.submenu).flatMap(\.items)
                .first(where: { $0.identifier == NSMenuItem.importFromDeviceIdentifier })?.submenu
            else { return }
            view.waiting = true
            // Continuity Camera picks the requestor from the focus as it stood before this turn of the run loop.
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) {
                devices.update()
                // Each device's header item has an action too; its first camera action is Take Photo.
                guard let take = devices.items.firstIndex(where: { $0.action == NSSelectorFromString("importFromDevice:") })
                else { return }
                devices.performActionForItem(at: take)
            }
        }
    }

    final class Requestor: NSView, @preconcurrency NSServicesMenuRequestor {
        var taken: (Data) -> Void = { _ in }
        /// Until the photo comes back, which goes to the first responder then: focus must not move away meanwhile.
        var waiting = false {
            didSet { if waiting { DispatchQueue.main.asyncAfter(deadline: .now() + 120) { [weak self] in self?.waiting = false } } }
        }

        override var acceptsFirstResponder: Bool { true }
        override func resignFirstResponder() -> Bool { !waiting }

        override func validRequestor(forSendType sendType: NSPasteboard.PasteboardType?, returnType: NSPasteboard.PasteboardType?) -> Any? {
            if waiting, sendType == nil, let returnType, NSImage.imageTypes.contains(returnType.rawValue) { return self }
            return super.validRequestor(forSendType: sendType, returnType: returnType)
        }

        func readSelection(from pasteboard: NSPasteboard) -> Bool {
            waiting = false
            guard let tiff = NSImage(pasteboard: pasteboard)?.tiffRepresentation,
                  let jpeg = NSBitmapImageRep(data: tiff)?.representation(using: .jpeg, properties: [.compressionFactor: 0.9])
            else { return false }
            taken(jpeg)
            return true
        }
    }
}
#endif
