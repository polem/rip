import CoreImage
import SwiftUI
import Vision

extension PhotoKind {
    var name: String {
        switch self {
        case .front: "Front"
        case .back: "Back"
        case .label(let side): side.map { "Label \($0)" } ?? "Label"
        case .runout: "Run-out"
        case .other: "Other"
        }
    }
}

/// The album's photos, each with what it shows, which the user corrects from its menu or full screen.
struct PhotoStrip: View {
    @Environment(Library.self) private var library
    let album: Album
    let changed: () -> Void
    @State private var deleting: Int?
    @State private var viewing: Int?
    #if os(macOS)
    private let thumbnail: CGFloat = 112
    #else
    private let thumbnail: CGFloat = 64
    #endif

    var body: some View {
        let sides = (0..<UInt32(max(album.sides.count, 2))).map { sideName(index: $0) }
        let kinds: [PhotoKind] = [.front, .back, .label(side: nil)] + sides.map { .label(side: $0) } + [.runout, .other]
        ScrollView(.horizontal) {
            HStack {
                ForEach(Array(album.photos.enumerated()), id: \.offset) { index, photo in
                    Button { viewing = index } label: {
                        VStack {
                            AsyncImage(url: (photo.crop ?? photo.file).map { library.file(album, $0) }) { $0.resizable().scaledToFill() } placeholder: {
                                Color.secondary.opacity(0.2)
                            }
                            .frame(width: thumbnail, height: thumbnail)
                            .clipShape(photo.crop != nil ? AnyShape(.circle) : AnyShape(.rect(cornerRadius: 4)))
                            Text(photo.kind.name).font(.caption)
                        }
                    }
                    .buttonStyle(.plain)
                    .contextMenu {
                        ForEach(kinds, id: \.self) { kind in
                            Button(kind.name) { set(index, kind) }
                        }
                        Divider()
                        Button("Delete Photo", systemImage: "trash", role: .destructive) { deleting = index }
                    }
                }
            }
        }
        .confirmationDialog("Delete this photo?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }), titleVisibility: .visible, presenting: deleting) { index in
            Button("Delete Photo", role: .destructive) { delete(index) }
        } message: { _ in
            Text("The photo is removed from the album.")
        }
        // Labels photographed before they were cropped get their crop the first time they are shown.
        .task(id: album.id) {
            for (index, photo) in album.photos.enumerated() {
                guard case .label = photo.kind, photo.crop == nil, let file = photo.file else { continue }
                let url = library.file(album, file)
                await crop(UInt32(index), of: photo.kind, in: album.id, library: library) { CIImage(contentsOf: url, options: [.applyOrientationProperty: true]) }
            }
        }
        #if os(iOS)
        .fullScreenCover(isPresented: Binding(get: { viewing != nil }, set: { if !$0 { viewing = nil } })) {
            PhotoViewer(id: album.id, index: $viewing, kinds: kinds, set: set, delete: delete)
        }
        #else
        .sheet(isPresented: Binding(get: { viewing != nil }, set: { if !$0 { viewing = nil } })) {
            PhotoViewer(id: album.id, index: $viewing, kinds: kinds, set: set, delete: delete)
                .frame(minWidth: 640, idealWidth: 900, minHeight: 560, idealHeight: 900)
        }
        #endif
    }

    private func delete(_ index: Int) {
        library.change { try $0.deletePhoto(album: album.id, photo: UInt32(index)) }
        if library.album(album.id)?.photos.isEmpty == false { changed() }
    }

    private func set(_ index: Int, _ kind: PhotoKind) {
        library.change { try $0.setPhotoKind(album: album.id, photo: UInt32(index), kind: kind) }
        guard let file = album.photos[index].file else { return changed() }
        let url = library.file(album, file)
        Task { [id = album.id] in
            await crop(UInt32(index), of: kind, in: id, library: library) { CIImage(contentsOf: url, options: [.applyOrientationProperty: true]) }
            changed()
        }
    }
}

/// The album's photos full screen from photo `index`, one after the other, zoomed by pinching, with what each shows
/// and its deletion; a label straightened, or as photographed.
private struct PhotoViewer: View {
    @Environment(Library.self) private var library
    @Environment(\.dismiss) private var dismiss
    let id: String
    @Binding var index: Int?
    let kinds: [PhotoKind]
    let set: (Int, PhotoKind) -> Void
    let delete: (Int) -> Void
    @State private var original = false
    @State private var deleting = false

    var body: some View {
        let album = library.album(id)
        let photos = album?.photos ?? []
        let current = min(index ?? 0, max(photos.count - 1, 0))
        let selection = Binding(get: { current }, set: { index = $0 })
        NavigationStack {
            Group {
                #if os(iOS)
                TabView(selection: selection) {
                    ForEach(photos.indices, id: \.self) { page in
                        ZoomedPhoto(url: album.flatMap { url(of: photos[page], in: $0) }, round: round(photos[page])).tag(page)
                    }
                }
                .tabViewStyle(.page(indexDisplayMode: .never))
                #else
                ZoomedPhoto(url: album.flatMap { photos.indices.contains(current) ? url(of: photos[current], in: $0) : nil },
                            round: photos.indices.contains(current) && round(photos[current]))
                    .id(current)
                #endif
            }
            .background(.black)
            .navigationTitle(photos.indices.contains(current) ? photos[current].kind.name : "")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { dismiss() }
                        .keyboardShortcut(.cancelAction)
                }
                #if os(macOS)
                ToolbarItemGroup(placement: .navigation) {
                    Button("Previous Photo", systemImage: "chevron.left") { selection.wrappedValue = current - 1 }
                        .keyboardShortcut(.leftArrow, modifiers: [])
                        .disabled(current == 0)
                    Button("Next Photo", systemImage: "chevron.right") { selection.wrappedValue = current + 1 }
                        .keyboardShortcut(.rightArrow, modifiers: [])
                        .disabled(current >= photos.count - 1)
                }
                #endif
                ToolbarItemGroup(placement: .primaryAction) {
                    if photos.indices.contains(current), photos[current].crop != nil {
                        Toggle("Original", systemImage: "crop", isOn: $original)
                    }
                    Menu("Shows", systemImage: "tag") {
                        ForEach(kinds, id: \.self) { kind in
                            Button(kind.name) { set(current, kind) }
                        }
                    }
                    Button("Delete Photo", systemImage: "trash", role: .destructive) { deleting = true }
                }
            }
            .confirmationDialog("Delete this photo?", isPresented: $deleting, titleVisibility: .visible) {
                Button("Delete Photo", role: .destructive) {
                    delete(current)
                    if library.album(id)?.photos.isEmpty != false { dismiss() }
                }
            } message: {
                Text("The photo is removed from the album.")
            }
        }
    }

    /// A label's crop is shown as the round label alone.
    private func round(_ photo: Photo) -> Bool { !original && photo.crop != nil }

    private func url(of photo: Photo, in album: Album) -> URL? {
        (original ? photo.file : photo.crop ?? photo.file).map { library.file(album, $0) }
    }
}

/// A photo fitted to the screen, zoomed by pinching and moved around once zoomed; a double tap zooms in or back.
private struct ZoomedPhoto: View {
    let url: URL?
    let round: Bool
    @State private var scale: CGFloat = 1
    @State private var pinched: CGFloat = 1
    @State private var offset: CGSize = .zero
    @State private var dragged: CGSize = .zero

    var body: some View {
        AsyncImage(url: url) { $0.resizable().scaledToFit().clipShape(round ? AnyShape(.circle) : AnyShape(.rect)) } placeholder: { ProgressView() }
            .scaleEffect(scale * pinched)
            .offset(x: offset.width + dragged.width, y: offset.height + dragged.height)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .contentShape(.rect)
            .gesture(MagnifyGesture()
                .onChanged { pinched = $0.magnification }
                .onEnded { _ in
                    scale = min(max(scale * pinched, 1), 6)
                    pinched = 1
                    if scale == 1 { offset = .zero }
                })
            // Unzoomed, a drag pages to the next photo.
            .simultaneousGesture(DragGesture()
                .onChanged { dragged = $0.translation }
                .onEnded { _ in
                    offset = CGSize(width: offset.width + dragged.width, height: offset.height + dragged.height)
                    dragged = .zero
                }, including: scale > 1 ? .all : .subviews)
            .onTapGesture(count: 2) {
                withAnimation {
                    scale = scale > 1 ? 1 : 2.5
                    offset = .zero
                }
            }
            .clipped()
    }
}

/// Crops photo `index` of album `id` as what it shows: a sleeve's front to the album's cover, a label to its label.
@MainActor func crop(_ index: UInt32, of kind: PhotoKind, in id: String, library: Library,
                     image: @escaping @Sendable () -> CIImage?) async {
    do {
        switch kind {
        case .front:
            if let cover = try await Task.detached(operation: { try sleeveCover(image()) }).value {
                library.change { try $0.photoCover(album: id, photo: index, jpeg: cover) }
            }
        case .label:
            if let label = try await Task.detached(operation: { try labelCrop(image()) }).value {
                library.change { try $0.photoCrop(album: id, photo: index, jpeg: label) }
            }
        case .back, .runout, .other:
            break
        }
    } catch {
        library.error = "\(error)"
    }
}

/// A photo upright, at most `size` pixels on its longest side: a phone's photo is stored sideways, its EXIF orientation
/// saying so, which Vision would not read.
func upright(_ photo: Data, size: Int) -> CGImage? {
    let options: [CFString: Any] = [
        kCGImageSourceCreateThumbnailFromImageAlways: true,
        kCGImageSourceCreateThumbnailWithTransform: true,
        kCGImageSourceThumbnailMaxPixelSize: size,
    ]
    return CGImageSourceCreateWithData(photo as CFData, nil).flatMap { CGImageSourceCreateThumbnailAtIndex($0, 0, options as CFDictionary) }
}

/// The sleeve filling most of the image: a square seen in perspective.
func sleeve(in image: CGImage) throws -> VNRectangleObservation? {
    let request = VNDetectRectanglesRequest()
    request.minimumAspectRatio = 0.7
    request.maximumAspectRatio = 1
    request.minimumSize = 0.4
    request.minimumConfidence = 0.6
    try VNImageRequestHandler(cgImage: image).perform([request])
    return request.results?.first
}

/// Whether a large round outline, a centre label's or the record's, is in the image.
func hasCircle(_ image: CGImage) throws -> Bool {
    let request = VNDetectContoursRequest()
    // Its default threshold, mid-grey, merges a dark label with a darker background.
    request.contrastPivot = nil
    try VNImageRequestHandler(cgImage: image).perform([request])
    guard let found = request.results?.first else { return false }
    let (width, height) = (Float(image.width), Float(image.height))
    return (0..<found.contourCount).contains { index in
        guard let points = try? found.contour(at: index).polygonApproximation(epsilon: 0.002).normalizedPoints, points.count > 8 else {
            return false
        }
        let scaled = points.map { SIMD2($0.x * width, $0.y * height) }
        let pairs = zip(scaled, scaled.dropFirst() + [scaled[0]])
        let area = abs(pairs.reduce(0) { $0 + $1.0.x * $1.1.y - $1.1.x * $1.0.y }) / 2
        let perimeter = pairs.reduce(0) { $0 + simd_distance($1.0, $1.1) }
        return area > 0.1 * width * height && 4 * .pi * area / (perimeter * perimeter) > 0.9
    }
}

/// The sleeve's front out of its photo, straightened square and upright: 1200 px, JPEG. Without a sleeve found, the
/// centre square.
func sleeveCover(_ image: CIImage?) throws -> Data? {
    guard let image, let cgImage = CIContext().createCGImage(image, from: image.extent) else { return nil }
    let corners = try sleeve(in: cgImage).map { sleeve in
        // Vision's coordinates start at the bottom left.
        [sleeve.topLeft, sleeve.topRight, sleeve.bottomRight, sleeve.bottomLeft].map { Corner(x: Float($0.x), y: Float(1 - $0.y)) }
    } ?? pixels(cgImage).flatMap { sleeveCorners(rgba: $0.rgba, width: $0.width, height: $0.height) }
    let square: CIImage
    if let corners {
        square = squared(image, corners)
    } else {
        let extent = image.extent
        let side = min(extent.width, extent.height)
        let centre = image.cropped(to: CGRect(x: extent.midX - side / 2, y: extent.midY - side / 2, width: side, height: side))
        square = centre.transformed(by: CGAffineTransform(translationX: -centre.extent.minX, y: -centre.extent.minY)
            .concatenating(CGAffineTransform(scaleX: 1200 / side, y: 1200 / side)))
    }
    return jpeg(try upright(square, quarterTurns: true))
}

/// The record's label out of its photo, straightened round and upright: 1200 px square, JPEG. None unless surely found.
func labelCrop(_ image: CIImage?) throws -> Data? {
    guard let image, let cgImage = CIContext().createCGImage(image, from: image.extent),
          let corners = pixels(cgImage).flatMap({ labelCorners(rgba: $0.rgba, width: $0.width, height: $0.height) }) else {
        return nil
    }
    return jpeg(try upright(squared(image, corners), quarterTurns: false))
}

/// The image's RGBA pixels, at most 512 on its longest side: enough to find outlines in.
private func pixels(_ image: CGImage) -> (rgba: Data, width: UInt32, height: UInt32)? {
    let scale = min(1, 512 / Double(max(image.width, image.height)))
    let (width, height) = (Int(Double(image.width) * scale), Int(Double(image.height) * scale))
    var rgba = Data(count: width * height * 4)
    let drawn = rgba.withUnsafeMutableBytes { bytes in
        let context = CGContext(data: bytes.baseAddress, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        context?.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        return context != nil
    }
    return drawn ? (rgba, UInt32(width), UInt32(height)) : nil
}

/// What of `image` lies within `corners`, relative to its size from its top left, straightened square: 1200 px, black
/// where out of the photo.
private func squared(_ image: CIImage, _ corners: [Corner]) -> CIImage {
    let extent = image.extent
    // Core Image's coordinates start at the bottom left.
    let point = { (c: Corner) in CIVector(x: extent.minX + CGFloat(c.x) * extent.width, y: extent.maxY - CGFloat(c.y) * extent.height) }
    let square = image.applyingFilter("CIPerspectiveCorrection", parameters: [
        "inputTopLeft": point(corners[0]), "inputTopRight": point(corners[1]),
        "inputBottomRight": point(corners[2]), "inputBottomLeft": point(corners[3]),
    ])
    let side = CGRect(x: 0, y: 0, width: 1200, height: 1200)
    return square.transformed(by: CGAffineTransform(translationX: -square.extent.minX, y: -square.extent.minY)
        .concatenating(CGAffineTransform(scaleX: side.width / square.extent.width, y: side.height / square.extent.height)))
        .composited(over: CIImage(color: .black).cropped(to: side))
        .cropped(to: side)
}

/// The square `image` turned for its text to read upright, by quarter turns only or by any angle; as it is without
/// text. Vision reads text at any angle and tells which way each line runs.
private func upright(_ image: CIImage, quarterTurns: Bool) throws -> CIImage {
    guard let cgImage = CIContext().createCGImage(image, from: image.extent) else { return image }
    let text = VNRecognizeTextRequest()
    text.recognitionLevel = .accurate
    try VNImageRequestHandler(cgImage: cgImage).perform([text])
    // Vision's coordinates, as Core Image's, start at the bottom left: on a square, they keep the lines' angles.
    let lines = (text.results ?? []).map { CGVector(dx: $0.bottomRight.x - $0.bottomLeft.x, dy: $0.bottomRight.y - $0.bottomLeft.y) }
    guard lines.count >= 3 else { return image }
    // The longer a line the more it tells; lines across the others, a barcode's digits, tell nothing.
    let sum = { (lines: [CGVector]) in atan2(lines.map(\.dy).reduce(0, +), lines.map(\.dx).reduce(0, +)) }
    let rough = sum(lines)
    var angle = sum(lines.filter { cos(atan2($0.dy, $0.dx) - rough) > cos(.pi / 6) })
    if quarterTurns {
        angle = (angle / (.pi / 2)).rounded() * .pi / 2
    }
    let extent = image.extent
    return image.transformed(by: CGAffineTransform(translationX: -extent.midX, y: -extent.midY)
        .concatenating(CGAffineTransform(rotationAngle: -angle))
        .concatenating(CGAffineTransform(translationX: extent.midX, y: extent.midY)))
        .composited(over: CIImage(color: .black).cropped(to: extent))
        .cropped(to: extent)
}

func jpeg(_ image: CIImage) -> Data? {
    CIContext().jpegRepresentation(of: image, colorSpace: CGColorSpace(name: CGColorSpace.sRGB)!,
                                   options: [CIImageRepresentationOption(rawValue: kCGImageDestinationLossyCompressionQuality as String): 0.85])
}
