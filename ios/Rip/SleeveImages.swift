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

/// The album's photos, each with what it shows, which the user corrects from its menu.
struct PhotoStrip: View {
    @Environment(Library.self) private var library
    let album: Album
    let changed: () -> Void
    @State private var deleting: Int?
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
                    Menu {
                        ForEach(kinds, id: \.self) { kind in
                            Button(kind.name) { set(index, kind) }
                        }
                        Divider()
                        Button("Delete Photo", systemImage: "trash", role: .destructive) { deleting = index }
                    } label: {
                        VStack {
                            AsyncImage(url: photo.file.map { library.file(album, $0) }) { $0.resizable().scaledToFill() } placeholder: {
                                Color.secondary.opacity(0.2)
                            }
                            .frame(width: thumbnail, height: thumbnail)
                            .clipShape(.rect(cornerRadius: 4))
                            Text(photo.kind.name).font(.caption)
                        }
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .confirmationDialog("Delete this photo?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }), titleVisibility: .visible, presenting: deleting) { index in
            Button("Delete Photo", role: .destructive) { delete(index) }
        } message: { _ in
            Text("The photo is removed from the album.")
        }
    }

    private func delete(_ index: Int) {
        library.change { try $0.deletePhoto(album: album.id, photo: UInt32(index)) }
        if library.album(album.id)?.photos.isEmpty == false { changed() }
    }

    private func set(_ index: Int, _ kind: PhotoKind) {
        library.change { try $0.setPhotoKind(album: album.id, photo: UInt32(index), kind: kind) }
        if kind == .front, let file = album.photos[index].file {
            let url = library.file(album, file)
            Task { [id = album.id] in
                if let cover = try? await Task.detached(operation: { try sleeveCover(CIImage(contentsOf: url)) }).value {
                    library.change { try $0.photoCover(album: id, photo: UInt32(index), jpeg: cover) }
                }
                changed()
            }
        } else {
            changed()
        }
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

/// The sleeve's front out of its photo, straightened square: 1200 px, JPEG. Without a sleeve found, the centre square.
func sleeveCover(_ image: CIImage?) throws -> Data? {
    guard let image, let cgImage = CIContext().createCGImage(image, from: image.extent) else { return nil }
    let extent = image.extent
    let square: CIImage
    if let sleeve = try sleeve(in: cgImage) {
        // Vision's and Core Image's coordinates both start at the bottom left.
        let point = { (p: CGPoint) in CIVector(x: p.x * extent.width, y: p.y * extent.height) }
        square = image.applyingFilter("CIPerspectiveCorrection", parameters: [
            "inputTopLeft": point(sleeve.topLeft), "inputTopRight": point(sleeve.topRight),
            "inputBottomLeft": point(sleeve.bottomLeft), "inputBottomRight": point(sleeve.bottomRight),
        ])
    } else {
        let side = min(extent.width, extent.height)
        square = image.cropped(to: CGRect(x: extent.midX - side / 2, y: extent.midY - side / 2, width: side, height: side))
    }
    let size = square.extent.size
    return jpeg(square.transformed(by: CGAffineTransform(translationX: -square.extent.minX, y: -square.extent.minY)
        .concatenating(CGAffineTransform(scaleX: 1200 / size.width, y: 1200 / size.height))))
}

func jpeg(_ image: CIImage) -> Data? {
    CIContext().jpegRepresentation(of: image, colorSpace: CGColorSpace(name: CGColorSpace.sRGB)!,
                                   options: [CIImageRepresentationOption(rawValue: kCGImageDestinationLossyCompressionQuality as String): 0.85])
}
