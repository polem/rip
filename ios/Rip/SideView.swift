import SwiftUI

/// A side's cut editor above its tracks, side by side when the screen is wider than tall.
struct SideView: View {
    @Environment(Library.self) private var library
    @Environment(Player.self) private var player
    let id: String
    let index: Int
    @State private var count = 0
    @State private var identifying: Int?
    @State private var soundOf: Int?
    @State private var playhead: Playhead?
    @State private var listening = Listening.processed
    /// Where "Play around" pauses.
    @State private var playUntil: UInt64?

    private var playing: Bool { playhead?.playing ?? false }

    var body: some View {
        if let album = library.album(id), album.sides.indices.contains(index) {
            content(album, album.sides[index])
        }
    }

    private func content(_ album: Album, _ side: Side) -> some View {
        GeometryReader { geometry in
            let wide = geometry.size.width > geometry.size.height
            let layout = wide ? AnyLayout(HStackLayout(alignment: .top, spacing: 0)) : AnyLayout(VStackLayout(spacing: 0))
            layout {
                VStack(spacing: 8) {
                    HStack {
                        Button(playing ? "Pause" : "Play", systemImage: playing ? "pause.fill" : "play.fill") {
                            if playing {
                                pause()
                            } else {
                                play(side, from: playhead.map { $0.frame < side.frames ? $0.frame : 0 } ?? 0)
                            }
                        }
                        .labelStyle(.iconOnly)
                        Picker("Sound", selection: $listening) {
                            Text("Raw").tag(Listening.raw)
                            Text("Processed").tag(Listening.processed)
                            Text("Clicks").tag(Listening.clicks)
                        }
                        .pickerStyle(.segmented)
                    }
                    CutEditor(id: id, index: index, side: side, playhead: playhead?.frame, playing: playing) { frame in
                        if playing {
                            play(side, from: frame)
                        } else {
                            playhead = Playhead(frame: frame, playing: false, processed: listening != .raw)
                        }
                    } playAround: { frame in
                        let reach = 3 * UInt64(side.rate)
                        play(side, from: frame > reach ? frame - reach : 0, until: frame + reach)
                    }
                    if wide { Spacer() }
                }
                .padding()
                .frame(maxWidth: wide ? geometry.size.width / 2 : .infinity)
                tracks(album, side)
            }
        }
        .background(Color.grouped)
        .navigationTitle("Side \(sideName(index: UInt32(index)))")
        .navigationDestination(item: $identifying) { SoundMatchView(id: id, side: index, track: $0) }
        .sheet(isPresented: Binding(get: { soundOf != nil }, set: { if !$0 { soundOf = nil } })) {
            if let soundOf { TrackSoundView(id: id, side: index, track: soundOf) }
        }
        .onAppear { count = side.tracks.count }
        .onDisappear {
            library.run { try library.ripper.stopPlayback() }
            playhead = nil
            library.run { try AudioSession.end() }
        }
        .onChange(of: listening) {
            if playing, let playhead { play(side, from: playhead.frame, until: playUntil) }
        }
        .task(id: playing) {
            while playing, !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(50))
                playhead = library.ripper.position()
                if let playUntil, let playhead, playhead.frame >= playUntil { pause() }
            }
        }
        .onChange(of: side.tracks.count) { count = side.tracks.count }
    }

    private func tracks(_ album: Album, _ side: Side) -> some View {
        List {
            Section("Tracks") {
                ForEach(Array(side.tracks.enumerated()), id: \.offset) { number, track in
                    HStack {
                        Text("\(sideName(index: UInt32(index)))\(number + 1)").monospacedDigit().foregroundStyle(.secondary)
                        VStack(alignment: .leading) {
                            TextField("Title", text: title(album, number))
                            if track.bpm != nil || track.key != nil {
                                Tempo(bpm: track.bpm, key: track.key)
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
                        if side.tracks.count > 1 {
                            Button("Remove", role: .destructive) {
                                library.change { try $0.removeTrack(album: id, side: UInt32(index), track: UInt32(number)) }
                            }
                        }
                        if number + 1 < side.tracks.count {
                            Button("Join next") {
                                library.change { try $0.mergeWithNext(album: id, side: UInt32(index), track: UInt32(number)) }
                            }
                        }
                    }
                }
            }
            Section {
                Button("Auto split", systemImage: "wand.and.stars") {
                    library.change { try $0.autoSplit(album: id, side: UInt32(index)) }
                }
                Stepper("\(count) tracks", value: $count, in: 1...40)
                Button("Split into \(count) tracks", systemImage: "scissors") {
                    library.change { try $0.resplit(album: id, side: UInt32(index), count: UInt32(count)) }
                }
                Button("Split at silences", systemImage: "waveform.path") {
                    library.change { try $0.resplit(album: id, side: UInt32(index), count: nil) }
                }
                Button("Trim silences", systemImage: "arrow.right.and.line.vertical.and.arrow.left") {
                    library.change { try $0.tighten(album: id, side: UInt32(index)) }
                }
            } footer: {
                Text("Auto split cuts after the release's tracklist and keeps its titles; splitting by count or silences loses them; trimming keeps them.")
            }
        }
    }

    private func title(_ album: Album, _ number: Int) -> Binding<String> {
        Binding(get: { album.sides[index].tracks[number].title }, set: { value in
            library.change { try $0.setTrackTitle(id: id, side: UInt32(index), track: UInt32(number), title: value) }
        })
    }

    private func play(_ side: Side, from frame: UInt64, until: UInt64? = nil) {
        playUntil = until
        player.pause()
        library.run {
            try AudioSession.preparePlayback(rate: side.rate)
            try library.ripper.play(album: id, side: UInt32(index), from: frame, processed: listening != .raw, clicks: listening == .clicks)
        }
        playhead = library.ripper.position()
    }

    private func pause() {
        playUntil = nil
        library.run { try library.ripper.pause() }
        playhead = library.ripper.position()
    }
}

private enum Listening {
    case raw, processed, clicks
}

/// A side's waveform, zoomed and scrolled, with its tracks shaded between their cuts, their beats and bars, and
/// lead-in and lead-out handles: drag one to move it, tap elsewhere to move the playhead, hold a track to join or
/// remove it.
private struct CutEditor: View {
    enum Edge: Hashable {
        /// A track's start or end that touches no other track: the lead-in, the lead-out, around a removed track.
        case start(Int), end(Int)
        /// Between track `i` and the next.
        case cut(Int)
    }

    /// The overview of frames `from..<to`.
    struct Peaks {
        var from = 0.0, to = 0.0, values: [Float] = []
    }

    /// A finger on the waveform.
    struct Touch {
        var edge: Edge?
        var start: Double
        var moved = false
        var held = false
    }

    @Environment(Library.self) private var library
    @AppStorage("snapMode") private var snapName = "silence"
    let id: String
    let index: Int
    let side: Side
    let playhead: UInt64?
    let playing: Bool
    let moveHead: (UInt64) -> Void
    let playAround: (UInt64) -> Void

    @State private var scale = 1.0
    /// The first frame shown.
    @State private var start = 0.0
    @State private var peaks = Peaks()
    @State private var selected: Edge?
    @State private var dragged: (edge: Edge, frame: UInt64)?
    @State private var touch: Touch?
    @State private var hold: Task<Void, Never>?
    /// The zoom and the frame under the fingers when a pinch began.
    @State private var pinch: (zoom: Double, frame: Double, x: Double)?
    @State private var menu: Int?
    @State private var snaps = 0

    private var span: Double { Double(max(side.frames, 1)) / scale }

    private static let snapModes: [(mode: SnapMode, name: String, icon: String)] = [
        (.silence, "Snap to silence", "dot.scope"), (.beat, "Snap to beat", "metronome"), (.off, "Don't snap", "nosign"),
    ]
    private var snap: (mode: SnapMode, name: String, icon: String) {
        Self.snapModes.first { "\($0.mode)" == snapName } ?? Self.snapModes[0]
    }
    private var analysed: Bool { side.tracks.contains { $0.grid != nil } }

    var body: some View {
        VStack(spacing: 8) {
            GeometryReader { geometry in
                waveform(width: geometry.size.width)
                    .task(id: [UInt64(start), UInt64(start + span), UInt64(geometry.size.width)]) {
                        await load(buckets: UInt32(geometry.size.width))
                    }
            }
            .frame(height: 140)
            .clipped()
            HStack {
                Text(cutTime(playhead ?? 0, side.rate)).monospacedDigit().foregroundStyle(.secondary)
                Spacer()
                Button("Zoom out", systemImage: "minus.magnifyingglass") { zoom(by: 0.5) }
                    .disabled(scale <= 1)
                Button("Zoom in", systemImage: "plus.magnifyingglass") { zoom(by: 2) }
                Menu {
                    ForEach(Self.snapModes, id: \.name) { option in
                        Button(option.name, systemImage: option.mode == snap.mode ? "checkmark" : option.icon) {
                            snapName = "\(option.mode)"
                        }
                        .disabled(option.mode == .beat && !analysed)
                    }
                    if !analysed { Text("Analyse to use the beat grid") }
                } label: {
                    Label(snap.name, systemImage: snap.icon)
                }
                Button("Cut here", systemImage: "scissors") {
                    if let playhead { library.change { try $0.splitAt(album: id, side: UInt32(index), frame: playhead) } }
                }
                .disabled(!side.tracks.contains { track in playhead.map { track.start < $0 && $0 < track.end } ?? false })
            }
            .labelStyle(.iconOnly)
            .buttonStyle(.bordered)
            selection
        }
        .sensoryFeedback(.impact(weight: .light), trigger: snaps)
        .onChange(of: side.tracks.count) { selected = nil }
        .onChange(of: playhead) {
            if playing, touch == nil, let playhead, Double(playhead) < start || Double(playhead) > start + span {
                scroll(to: Double(playhead) - span / 10)
            }
        }
        .confirmationDialog(menu.map { label(track: $0) } ?? "", isPresented: Binding(get: { menu != nil }, set: { if !$0 { menu = nil } }), titleVisibility: .visible, presenting: menu) { track in
            if track + 1 < side.tracks.count {
                Button("Join with next") {
                    library.change { try $0.mergeWithNext(album: id, side: UInt32(index), track: UInt32(track)) }
                }
            }
            if side.tracks.count > 1 {
                Button("Remove", role: .destructive) {
                    library.change { try $0.removeTrack(album: id, side: UInt32(index), track: UInt32(track)) }
                }
            }
        }
    }

    @ViewBuilder private var selection: some View {
        if let selected, let frame = frame(of: selected) {
            VStack(spacing: 8) {
                HStack {
                    Text(label(selected)).foregroundStyle(.secondary)
                    Text(cutTime(frame, side.rate)).monospacedDigit().bold()
                    Spacer()
                    Button("Play around", systemImage: "play.circle") { playAround(frame) }
                }
                HStack {
                    ForEach([(-1.0, "−1 s"), (-0.1, "−0.1 s"), (0.1, "+0.1 s"), (1.0, "+1 s")], id: \.0) { seconds, name in
                        Button(name) {
                            move(selected, to: UInt64(max(0, Double(frame) + seconds * Double(side.rate))))
                        }
                        .buttonStyle(.bordered)
                        .frame(maxWidth: .infinity)
                    }
                }
                .monospacedDigit()
            }
        } else {
            Text("Drag a cut to move it, tap to move the playhead, hold a track to join or remove it.")
                .font(.footnote)
                .fixedSize(horizontal: false, vertical: true)
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func waveform(width: Double) -> some View {
        Canvas { context, size in
            let x = { (frame: Double) in (frame - start) / span * size.width }
            for (i, track) in side.tracks.enumerated() {
                let region = CGRect(x: x(Double(track.start)), y: 0, width: x(Double(track.end)) - x(Double(track.start)), height: size.height)
                guard region.maxX > 0, region.minX < size.width else { continue }
                context.fill(Path(region), with: .color(.accentColor.opacity(i.isMultiple(of: 2) ? 0.18 : 0.08)))
                var inside = context
                inside.clip(to: Path(region))
                inside.draw(Text(label(track: i)).font(.caption2), at: CGPoint(x: max(region.minX, 0) + 4, y: 2), anchor: .topLeading)
            }
            if !peaks.values.isEmpty {
                let step = (peaks.to - peaks.from) / Double(peaks.values.count)
                var heard = Path(), left = Path()
                for (i, peak) in peaks.values.enumerated() {
                    let frame = peaks.from + Double(i) * step
                    let bar = x(frame)
                    guard bar + 1 > 0, bar < size.width else { continue }
                    let height = CGFloat(peak) * (size.height - 20)
                    let rect = CGRect(x: bar, y: (size.height - height) / 2 + 8, width: max(x(frame + step) - bar, 1), height: height)
                    if side.tracks.contains(where: { Double($0.start) <= frame && frame < Double($0.end) }) {
                        heard.addRect(rect)
                    } else {
                        left.addRect(rect)
                    }
                }
                context.fill(heard, with: .color(.primary.opacity(0.7)))
                context.fill(left, with: .color(.secondary.opacity(0.5)))
            }
            var beats = Path(), bars = Path()
            for track in side.tracks {
                guard let grid = track.grid else { continue }
                let period = Double(side.rate) * 60 / grid.bpm
                let pixels = period / span * size.width
                guard 4 * pixels >= 6 else { continue }
                let downbeat = Double(grid.downbeat)
                let (from, to) = (max(Double(track.start), start), min(Double(track.end), start + span))
                for n in stride(from: ((from - downbeat) / period).rounded(.up), through: ((to - downbeat) / period).rounded(.down), by: 1) {
                    let at = x(downbeat + n * period)
                    if n.truncatingRemainder(dividingBy: 4) == 0 {
                        bars.addRect(CGRect(x: at - 0.5, y: 0, width: 1, height: size.height))
                    } else if pixels >= 6 {
                        beats.addRect(CGRect(x: at - 0.25, y: 0, width: 0.5, height: size.height))
                    }
                }
            }
            context.fill(beats, with: .color(.primary.opacity(0.25)))
            context.fill(bars, with: .color(.primary.opacity(0.6)))
            for (edge, frame) in edges {
                let at = x(Double(frame))
                let color: Color = edge == selected ? .accentColor : .accentColor.opacity(0.6)
                context.fill(Path(CGRect(x: at - 1, y: 0, width: edge == selected ? 3 : 2, height: size.height)), with: .color(color))
                let knob = if case .cut = edge { size.height - 14 } else { 0.0 }
                context.fill(Path(ellipseIn: CGRect(x: at - 7, y: knob, width: 14, height: 14)), with: .color(color))
            }
            if let playhead {
                context.fill(Path(CGRect(x: x(Double(playhead)) - 1, y: 0, width: 2, height: size.height)), with: .color(.primary))
            }
        }
        .contentShape(Rectangle())
        .gesture(drag(width: width))
        .simultaneousGesture(magnify(width: width))
    }

    private func drag(width: Double) -> some Gesture {
        DragGesture(minimumDistance: 0)
            .onChanged { value in
                if pinch != nil { return }
                if touch == nil {
                    touch = Touch(edge: edge(near: value.startLocation.x, width: width), start: start)
                    let pressed = frame(at: value.startLocation.x, width: width)
                    hold = Task {
                        try? await Task.sleep(for: .milliseconds(500))
                        guard !Task.isCancelled, touch?.moved == false else { return }
                        touch?.held = true
                        menu = side.tracks.firstIndex { $0.start <= pressed && pressed < $0.end }
                    }
                }
                guard var t = touch, !t.held, t.moved || abs(value.translation.width) > 8 else { return }
                t.moved = true
                touch = t
                hold?.cancel()
                if let edge = t.edge {
                    selected = edge
                    dragged = (edge, frame(at: value.location.x, width: width))
                } else {
                    scroll(to: t.start - value.translation.width / width * span)
                }
            }
            .onEnded { value in
                hold?.cancel()
                defer { touch = nil }
                guard let t = touch, !t.held, pinch == nil else { return }
                if let dragged {
                    release(dragged.edge, at: dragged.frame)
                } else if !t.moved {
                    selected = t.edge
                    if t.edge == nil { moveHead(frame(at: value.location.x, width: width)) }
                }
            }
    }

    private func magnify(width: Double) -> some Gesture {
        MagnifyGesture()
            .onChanged { value in
                if pinch == nil {
                    hold?.cancel()
                    dragged = nil
                    pinch = (scale, start + value.startLocation.x / width * span, value.startLocation.x / width)
                }
                if let pinch { zoom(to: pinch.zoom * value.magnification, keeping: pinch.frame, at: pinch.x) }
            }
            .onEnded { _ in pinch = nil }
    }

    /// Each handle and the frame it is at, the one dragged where the finger is.
    private var edges: [(edge: Edge, frame: UInt64)] {
        let tracks = side.tracks
        guard let first = tracks.first, let last = tracks.last else { return [] }
        var edges: [(edge: Edge, frame: UInt64)] = [(.start(0), first.start)]
        for i in tracks.indices.dropLast() {
            if tracks[i].end == tracks[i + 1].start {
                edges.append((.cut(i), tracks[i].end))
            } else {
                edges += [(.end(i), tracks[i].end), (.start(i + 1), tracks[i + 1].start)]
            }
        }
        edges.append((.end(tracks.count - 1), last.end))
        return edges.map { $0.edge == dragged?.edge ? ($0.edge, dragged!.frame) : $0 }
    }

    private func frame(of edge: Edge) -> UInt64? {
        edges.first { $0.edge == edge }?.frame
    }

    private func edge(near x: Double, width: Double) -> Edge? {
        edges.map { ($0.edge, abs((Double($0.frame) - start) / span * width - x)) }
            .filter { $0.1 < 22 }
            .min { $0.1 < $1.1 }?.0
    }

    private func frame(at x: Double, width: Double) -> UInt64 {
        UInt64(min(max(start + x / width * span, 0), Double(side.frames)))
    }

    private func label(track: Int) -> String {
        let title = side.tracks[track].title
        return "\(sideName(index: UInt32(index)))\(track + 1)\(title.isEmpty ? "" : " \(title)")"
    }

    private func label(_ edge: Edge) -> String {
        let name = { (track: Int) in "\(sideName(index: UInt32(index)))\(track + 1)" }
        return switch edge {
        case .start(let track): "\(name(track)) start"
        case .end(let track): "\(name(track)) end"
        case .cut(let track): "\(name(track)) | \(name(track + 1))"
        }
    }

    private func release(_ edge: Edge, at frame: UInt64) {
        var frame = frame
        if snap.mode != .off, let snapped = library.run({ try library.ripper.snap(album: id, side: UInt32(index), frame: frame, mode: snap.mode) }) {
            frame = snapped
            snaps += 1
        }
        move(edge, to: frame)
        dragged = nil
    }

    private func move(_ edge: Edge, to frame: UInt64) {
        let side = UInt32(index)
        library.change {
            switch edge {
            case .start(let track): try $0.trim(album: id, side: side, track: UInt32(track), start: frame, end: nil)
            case .end(let track): try $0.trim(album: id, side: side, track: UInt32(track), start: nil, end: frame)
            case .cut(let track): try $0.moveCut(album: id, side: side, cut: UInt32(track), frame: frame)
            }
        }
    }

    /// Around the selected handle, else the playhead, else the middle.
    private func zoom(by factor: Double) {
        let visible = { (frame: UInt64) in Double(frame) >= start && Double(frame) <= start + span ? Double(frame) : nil }
        let frame = selected.flatMap(frame(of:)).flatMap(visible) ?? playhead.flatMap(visible) ?? start + span / 2
        zoom(to: scale * factor, keeping: frame, at: (frame - start) / span)
    }

    /// Down to two seconds across: levels are 50 ms apart.
    private func zoom(to zoom: Double, keeping frame: Double, at fraction: Double) {
        scale = min(max(zoom, 1), max(1, Double(side.frames) / Double(2 * side.rate)))
        scroll(to: frame - fraction * span)
    }

    private func scroll(to frame: Double) {
        start = min(max(frame, 0), Double(side.frames) - span)
    }

    private func load(buckets: UInt32) async {
        try? await Task.sleep(for: .milliseconds(30))
        guard !Task.isCancelled, buckets > 0 else { return }
        let (from, to) = (UInt64(start), UInt64(start + span))
        let values = await library.detached { [id, index] in
            try $0.overview(album: id, side: UInt32(index), from: from, to: to, buckets: buckets)
        }
        if let values { peaks = Peaks(from: Double(from), to: Double(to), values: values) }
    }
}

/// `m:ss.t`.
private func cutTime(_ frame: UInt64, _ rate: UInt32) -> String {
    let tenths = Int(frame * 10 / UInt64(max(rate, 1)))
    return String(format: "%d:%02d.%d", tenths / 600, tenths / 10 % 60, tenths % 10)
}
