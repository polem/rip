import SwiftUI

struct RecordView: View {
    @Environment(Library.self) private var library
    @Environment(\.dismiss) private var dismiss
    let id: String
    @State private var inputs: [InputChoice] = []
    @State private var input: String?
    @State private var pairs: [String] = []
    @State private var pair = 0
    @State private var recording = false
    @State private var busy = false
    @State private var status: Status?
    @State private var stopReason: StopReason?
    /// The session plays as it records: on iOS, listening can be switched only then.
    @State private var sessionPlays = false
    @State private var classifier: MusicClassifier?
    /// The side being recorded, and its peaks as of `drawn` frames.
    @State private var side: UInt32 = 0
    @State private var peaks: [Float] = []
    @State private var drawn: UInt64 = 0
    @State private var readingLabel = false

    var body: some View {
        @Bindable var library = library
        NavigationStack {
            Form {
                Picker("Input", selection: $input) {
                    Text("Default").tag(String?.none)
                    ForEach(inputs) { Text($0.name).tag(String?.some($0.id)) }
                }
                .disabled(recording)
                if pairs.count > 1 {
                    Picker("Channels", selection: $pair) {
                        ForEach(pairs.indices, id: \.self) { Text(pairs[$0]).tag($0) }
                    }
                    .disabled(recording)
                }
                if let choice, let letter = phonoInput(name: choice.name, pair: UInt16(pair)) {
                    Label("Set input \(letter) to Phono in the interface's settings", systemImage: "info.circle")
                }
                Section {
                    meter("L", status?.leftDb ?? -90)
                    meter("R", status?.rightDb ?? -90)
                } footer: {
                    Text("Keep the loudest passages under −1 dB.")
                }
                Section {
                    Toggle("Listen", isOn: $library.listen).disabled(listenLocked)
                } footer: {
                    Text("Plays the input in wired or USB headphones while recording.")
                }
                Section {
                    Toggle("Auto-start", isOn: $library.autoStart).disabled(recording)
                } footer: {
                    Text("Waits for the record: recording starts when the needle drops, with the 10 s before it.")
                }
                if status?.armed != false, let album = library.album(id) {
                    LabelPhoto(id: id, side: sideName(index: UInt32(album.sides.count)), reading: $readingLabel)
                }
                if let status, status.armed {
                    Label("Waiting for the record…", systemImage: "hourglass")
                } else if let status {
                    LabeledContent("Time", value: duration(frames: status.frames, rate: status.rate))
                    LabeledContent("Rate", value: "\(status.rate) Hz · 24-bit")
                    if library.sampleRate != 0, status.rate != UInt32(library.sampleRate) {
                        Label("The input has no \(library.sampleRate) Hz: recording at its nearest, \(status.rate) Hz", systemImage: "info.circle")
                    }
                    if status.dropped > 0 || status.errors > 0 {
                        Label("\(status.dropped) frames lost, \(status.errors) errors: this take has gaps", systemImage: "exclamationmark.triangle")
                            .foregroundStyle(.red)
                    }
                    if status.quiet {
                        Label("Very low level: is the input set to Phono?", systemImage: "speaker.slash")
                            .foregroundStyle(.orange)
                    }
                    if !peaks.isEmpty {
                        Section {
                            waveform(status.tracks)
                            ForEach(status.tracks.indices, id: \.self) { trackRow(status, $0) }
                        } footer: {
                            Text("Cuts and names may still change until the side is stopped.")
                        }
                    }
                }
                Button(recording ? "Stop" : "Record", systemImage: recording ? "stop.fill" : "record.circle") {
                    recording ? stop() : start()
                }
                .tint(.red)
                .disabled(busy || readingLabel)
            }
            .navigationTitle("Record a side")
            .toolbar {
                Button("Close") { dismiss() }.disabled(recording || busy)
            }
        }
        .interactiveDismissDisabled(recording || busy)
        .onAppear {
            inputs = AudioSession.inputs(library.ripper)
            if library.autoStart { start() }
        }
        .onDisappear {
            if !recording { AudioSession.end() }
            switch stopReason {
            case .silence: library.notice = "Stopped after \(library.stopAfterSilence) s of silence"
            case .lockedGroove: library.notice = "Stopped at the run-out groove"
            case nil: break
            }
        }
        .onChange(of: input) {
            choosePair()
            rearm()
        }
        .onChange(of: pair) {
            if let choice { UserDefaults.standard.set(pair, forKey: Self.pairKey(choice)) }
            rearm()
        }
        .onChange(of: library.listen) { rearm() }
        .onChange(of: library.autoStart) { if library.autoStart, !recording, !busy { start() } }
        .task(id: recording) {
            while recording, !Task.isCancelled {
                let status = library.ripper.status()
                self.status = status
                classifier?.feed()
                if !status.armed, status.frames >= drawn + UInt64(status.rate) {
                    peaks = (try? library.ripper.overview(album: id, side: side, from: 0, to: status.frames, buckets: 300)) ?? peaks
                    drawn = status.frames
                }
                if !status.recording {
                    stopReason = status.stopReason
                    stop()
                }
                try? await Task.sleep(for: .milliseconds(50))
            }
        }
    }

    private var choice: InputChoice? { inputs.first { $0.id == input } }

    /// Switching a running session from `.record` to `.playAndRecord` would reconfigure the input under the take:
    /// while armed, nothing is taken yet and it is armed again.
    private var listenLocked: Bool {
        #if os(iOS)
        recording && status?.armed == false && !sessionPlays
        #else
        false
        #endif
    }

    /// Each interface's pair last recorded, by its name.
    private static func pairKey(_ input: InputChoice) -> String { "pair.\(input.name)" }

    private func choosePair() {
        pairs = []
        pair = 0
        guard let choice else { return }
        do {
            pairs = inputPairs(name: choice.name, channels: UInt16(try AudioSession.channels(choice)))
        } catch {
            library.error = "\(error)"
            return
        }
        pair = min(UserDefaults.standard.integer(forKey: Self.pairKey(choice)), pairs.count - 1)
    }

    private func meter(_ name: String, _ db: Float) -> some View {
        LabeledContent(name) {
            GeometryReader { geometry in
                ZStack(alignment: .leading) {
                    Capsule().fill(.quaternary)
                    Capsule().fill(db > -1 ? .red : db > -6 ? .yellow : .green)
                        .frame(width: geometry.size.width * CGFloat(max(0, min(1, (db + 60) / 60))))
                }
            }
            .frame(height: 10)
            Text(db <= -90 ? "−∞" : String(format: "%.0f", db)).monospacedDigit().frame(width: 36, alignment: .trailing)
        }
    }

    private func waveform(_ tracks: [Track]) -> some View {
        Canvas { context, size in
            let (mid, step) = (size.height / 2, size.width / CGFloat(peaks.count))
            var heard = Path()
            for (i, peak) in peaks.enumerated() {
                let height = max(CGFloat(peak) * size.height, 1)
                heard.addRect(CGRect(x: CGFloat(i) * step, y: mid - height / 2, width: max(step - 0.5, 0.5), height: height))
            }
            context.fill(heard, with: .color(.accentColor))
            for track in tracks.dropFirst() where track.start < drawn {
                let x = size.width * CGFloat(track.start) / CGFloat(drawn)
                context.fill(Path(CGRect(x: x - 1, y: 0, width: 2, height: size.height)), with: .color(.orange))
            }
        }
        .frame(height: 80)
    }

    private func trackRow(_ status: Status, _ index: Int) -> some View {
        let track = status.tracks[index]
        let analysed = [track.bpm.map { String(format: "%.0f BPM", $0) }, track.key].compactMap { $0 }
        let playing = index == status.tracks.count - 1 && status.recording
        return LabeledContent(track.title.isEmpty ? "Track \(index + 1)" : track.title) {
            Text(playing ? "Playing…" : analysed.joined(separator: " · "))
        }
    }

    private func start() {
        busy = true
        Task { [id, pair, ripper = library.ripper, listen = library.listen, rate = library.sampleRate] in
            defer { busy = false }
            do {
                let device = try await AudioSession.prepare(input, listen: listen, rate: rate)
                sessionPlays = listen
                (side, peaks, drawn) = (UInt32(library.album(id)?.sides.count ?? 0), [], 0)
                try await Task.detached { try ripper.start(album: id, input: device, pair: UInt16(pair)) }.value
                classifier = MusicClassifier(ripper: ripper)
                recording = true
                setIdleTimer(disabled: true)
            } catch {
                AudioSession.end()
                library.error = "\(error)"
            }
        }
    }

    /// Arms again on the input, pair and listening chosen, while waiting for the record: nothing was taken yet.
    private func rearm() {
        guard recording, status?.armed == true, !busy else { return }
        recording = false
        busy = true
        classifier?.finish()
        classifier = nil
        Task {
            _ = await library.detached { try $0.stop() }
            status = nil
            busy = false
            start()
        }
    }

    private func stop() {
        recording = false
        busy = true
        setIdleTimer(disabled: false)
        classifier?.finish()
        classifier = nil
        Task {
            await library.changeDetached { try $0.stop() }
            AudioSession.end()
            // The new side is then named and cut after the sleeve's tracklist.
            if library.album(id)?.photos.contains(where: { !$0.lines.isEmpty }) == true {
                Task { [library] in await library.readSleeve(id) }
            }
            dismiss()
        }
    }

    private func setIdleTimer(disabled: Bool) {
        #if os(iOS)
        UIApplication.shared.isIdleTimerDisabled = disabled
        #endif
    }
}
