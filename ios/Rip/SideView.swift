import SwiftUI

/// A side's waveform with its cuts, and its tracks: tap the waveform to cut there.
struct SideView: View {
    @Environment(Library.self) private var library
    let id: String
    let index: Int
    @State private var overview: [Float] = []
    @State private var count = 0
    @State private var identifying: Int?

    var body: some View {
        if let album = library.album(id), album.sides.indices.contains(index) {
            content(album, album.sides[index])
        }
    }

    private func content(_ album: Album, _ side: Side) -> some View {
        List {
            Section {
                waveform(side).frame(height: 120).listRowInsets(EdgeInsets())
                Stepper("\(count) tracks", value: $count, in: 1...40)
                Button("Split into \(count) tracks", systemImage: "scissors") {
                    library.change { try $0.resplit(album: id, side: UInt32(index), count: UInt32(count)) }
                }
                Button("Split at silences", systemImage: "waveform.path") {
                    library.change { try $0.resplit(album: id, side: UInt32(index), count: nil) }
                }
            } footer: {
                Text("Tap the waveform to cut a track there.")
            }
            Section("Tracks") {
                ForEach(Array(side.tracks.enumerated()), id: \.offset) { number, track in
                    HStack {
                        Text("\(sideName(index: UInt32(index)))\(number + 1)").monospacedDigit().foregroundStyle(.secondary)
                        TextField("Title", text: title(album, number))
                        Text(duration(frames: track.end - track.start, rate: side.rate)).monospacedDigit().foregroundStyle(.secondary)
                    }
                    .swipeActions(edge: .leading) {
                        Button("Identify by sound", systemImage: "waveform.badge.magnifyingglass") { identifying = number }
                    }
                    .swipeActions {
                        if number + 1 < side.tracks.count {
                            Button("Join next") {
                                library.change { try $0.mergeWithNext(album: id, side: UInt32(index), track: UInt32(number)) }
                            }
                        }
                    }
                }
            }
        }
        .navigationTitle("Side \(sideName(index: UInt32(index)))")
        .navigationDestination(item: $identifying) { SoundMatchView(id: id, side: index, track: $0) }
        .onAppear { count = side.tracks.count }
        .task { [id, index] in
            overview = await library.detached { try $0.overview(album: id, side: UInt32(index), buckets: 600) } ?? []
        }
        .onChange(of: side.tracks.count) { count = side.tracks.count }
    }

    private func title(_ album: Album, _ number: Int) -> Binding<String> {
        Binding(get: { album.sides[index].tracks[number].title }, set: { value in
            library.change { try $0.setTrackTitle(id: id, side: UInt32(index), track: UInt32(number), title: value) }
        })
    }

    private func waveform(_ side: Side) -> some View {
        GeometryReader { geometry in
            let width = geometry.size.width
            Canvas { context, size in
                let step = size.width / CGFloat(max(overview.count, 1))
                var bars = Path()
                for (i, peak) in overview.enumerated() {
                    let height = CGFloat(peak) * size.height
                    bars.addRect(CGRect(x: CGFloat(i) * step, y: (size.height - height) / 2, width: max(step, 1), height: height))
                }
                context.fill(bars, with: .color(.accentColor))
                for track in side.tracks {
                    let x = CGFloat(Double(track.start) / Double(max(side.frames, 1))) * size.width
                    context.fill(Path(CGRect(x: x, y: 0, width: 1.5, height: size.height)), with: .color(.red))
                }
            }
            .contentShape(Rectangle())
            .onTapGesture { location in
                let frame = UInt64(Double(location.x / width) * Double(side.frames))
                library.change { try $0.splitAt(album: id, side: UInt32(index), frame: frame) }
            }
        }
    }
}
