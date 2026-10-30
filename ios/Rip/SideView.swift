import SwiftUI

/// A side's waveform with its cuts and playhead, and its tracks: tap the waveform to cut there, a cut to play
/// from just before it.
struct SideView: View {
    @Environment(Library.self) private var library
    let id: String
    let index: Int
    @State private var overview: [Float] = []
    @State private var count = 0
    @State private var identifying: Int?
    @State private var soundOf: Int?
    @State private var playhead: Playhead?
    @State private var processed = true

    private var playing: Bool { playhead?.playing ?? false }

    var body: some View {
        if let album = library.album(id), album.sides.indices.contains(index) {
            content(album, album.sides[index])
        }
    }

    private func content(_ album: Album, _ side: Side) -> some View {
        List {
            Section {
                waveform(side).frame(height: 120).listRowInsets(EdgeInsets())
                HStack {
                    Button(playing ? "Pause" : "Play", systemImage: playing ? "pause.fill" : "play.fill") {
                        if playing {
                            pause()
                        } else {
                            play(side, from: playhead.map { $0.frame < side.frames ? $0.frame : 0 } ?? 0)
                        }
                    }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.borderless)
                    Picker("Sound", selection: $processed) {
                        Text("Raw").tag(false)
                        Text("Processed").tag(true)
                    }
                    .pickerStyle(.segmented)
                }
                Stepper("\(count) tracks", value: $count, in: 1...40)
                Button("Split into \(count) tracks", systemImage: "scissors") {
                    library.change { try $0.resplit(album: id, side: UInt32(index), count: UInt32(count)) }
                }
                Button("Split at silences", systemImage: "waveform.path") {
                    library.change { try $0.resplit(album: id, side: UInt32(index), count: nil) }
                }
            } footer: {
                Text("Tap the waveform to cut a track there, a cut to play from just before it.")
            }
            Section("Tracks") {
                ForEach(Array(side.tracks.enumerated()), id: \.offset) { number, track in
                    HStack {
                        Text("\(sideName(index: UInt32(index)))\(number + 1)").monospacedDigit().foregroundStyle(.secondary)
                        VStack(alignment: .leading) {
                            TextField("Title", text: title(album, number))
                            if let analysis = analysis(track) {
                                Text(analysis).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                        Button("Sound", systemImage: track.sound == nil ? "slider.horizontal.3" : "slider.horizontal.below.square.filled.and.square") {
                            soundOf = number
                        }
                        .labelStyle(.iconOnly)
                        .buttonStyle(.borderless)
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
        .sheet(isPresented: Binding(get: { soundOf != nil }, set: { if !$0 { soundOf = nil } })) {
            if let soundOf { TrackSoundView(id: id, side: index, track: soundOf) }
        }
        .onAppear { count = side.tracks.count }
        .onDisappear {
            library.run { try library.ripper.stopPlayback() }
            playhead = nil
            AudioSession.end()
        }
        .onChange(of: processed) {
            if playing, let playhead { play(side, from: playhead.frame) }
        }
        .task(id: playing) {
            while playing, !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(50))
                playhead = library.ripper.position()
            }
        }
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

    private func analysis(_ track: Track) -> String? {
        let parts = [track.bpm.map { "\(Int($0.rounded())) BPM" }, track.key].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private func play(_ side: Side, from frame: UInt64) {
        library.run {
            try AudioSession.preparePlayback(rate: side.rate)
            try library.ripper.play(album: id, side: UInt32(index), from: frame, processed: processed)
        }
        playhead = library.ripper.position()
    }

    private func pause() {
        library.run { try library.ripper.pause() }
        playhead = library.ripper.position()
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
                    context.fill(Path(CGRect(x: x(track.start, side, size.width), y: 0, width: 1.5, height: size.height)), with: .color(.red))
                }
                if let playhead {
                    context.fill(Path(CGRect(x: x(playhead.frame, side, size.width), y: 0, width: 2, height: size.height)), with: .color(.primary))
                }
            }
            .contentShape(Rectangle())
            .onTapGesture { location in
                if let cut = side.tracks.map(\.start).first(where: { abs(x($0, side, width) - location.x) < 12 }) {
                    let before = 3 * UInt64(side.rate)
                    play(side, from: cut > before ? cut - before : 0)
                } else {
                    let frame = UInt64(Double(location.x / width) * Double(side.frames))
                    library.change { try $0.splitAt(album: id, side: UInt32(index), frame: frame) }
                }
            }
        }
    }

    private func x(_ frame: UInt64, _ side: Side, _ width: CGFloat) -> CGFloat {
        CGFloat(Double(frame) / Double(max(side.frames, 1))) * width
    }
}
