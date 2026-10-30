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
    /// The input is open only to be listened to and metered: Record starts its take.
    @State private var listening = false
    @AppStorage("checklistHidden") private var checklistHidden = false
    @State private var checklistDone = false

    var body: some View {
        @Bindable var library = library
        NavigationStack {
            Form {
                if !checklistHidden, !checklistDone, library.album(id)?.sides.isEmpty == true {
                    checklist
                }
                Picker("Input", selection: $input) {
                    Text("Default").tag(String?.none)
                    ForEach(inputs) { Text($0.name).tag(String?.some($0.id)) }
                }
                .disabled((recording && !waiting) || busy)
                if pairs.count > 1 {
                    Picker("Channels", selection: $pair) {
                        ForEach(pairs.indices, id: \.self) { Text(pairs[$0]).tag($0) }
                    }
                    .disabled((recording && !waiting) || busy)
                }
                if let choice, let letter = phonoInput(name: choice.name, pair: UInt16(pair)) {
                    Label("Set input \(letter) to Phono in the interface's settings", systemImage: "info.circle")
                }
                Section {
                    meter("L", status?.leftDb ?? -90)
                    meter("R", status?.rightDb ?? -90)
                    advice
                } footer: {
                    Text("Music should peak around −12 dB, in the marked zone.")
                }
                Section {
                    Toggle("Listen", isOn: $library.listen).disabled(listenLocked)
                } footer: {
                    Text("Plays the input in wired or USB headphones while recording.")
                }
                Section {
                    Toggle("Auto-start", isOn: $library.autoStart).disabled((recording && !waiting) || busy)
                } footer: {
                    Text("Waits for the record: recording starts when the needle drops, with the 10 s before it.")
                }
                if status?.armed != false || readingLabel, let album = library.album(id) {
                    LabelPhoto(id: id, side: sideName(index: UInt32(album.sides.count)), reading: $readingLabel)
                }
                if let status, status.armed {
                    if status.noSignal {
                        Label("No signal on this input — check the interface and pair", systemImage: "exclamationmark.triangle")
                            .foregroundStyle(.orange)
                    } else if !listening {
                        Label("Waiting for the record…", systemImage: "hourglass")
                    }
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
                let stops = recording && !listening && !waiting
                Button(stops ? "Stop" : waiting && !listening ? "Record now" : "Record", systemImage: stops ? "stop.fill" : "record.circle") {
                    if stops {
                        stop()
                    } else if recording {
                        library.ripper.begin()
                        listening = false
                    } else {
                        start()
                    }
                }
                .tint(.red)
                .disabled(busy || (readingLabel && !recording))
            }
            .navigationTitle("Record a side")
            .toolbar {
                Button("Close") { close() }.disabled((recording && !waiting) || busy)
            }
        }
        .interactiveDismissDisabled(recording || busy)
        .onAppear {
            inputs = AudioSession.inputs(library.ripper)
            if let remembered = UserDefaults.standard.string(forKey: Self.inputKey), inputs.contains(where: { $0.id == remembered }) {
                input = remembered
                choosePair()
            }
            open()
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
            UserDefaults.standard.set(input, forKey: Self.inputKey)
            reopen(choosingPair: true)
        }
        .onChange(of: pair) {
            if let choice { UserDefaults.standard.set(pair, forKey: Self.pairKey(choice)) }
            reopen()
        }
        .onChange(of: library.listen) { reopen() }
        .onChange(of: library.autoStart) { reopen() }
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

    /// Armed: nothing is taken yet.
    private var waiting: Bool { recording && status?.armed == true }

    /// Switching a running session from `.record` to `.playAndRecord` would reconfigure the input under the take:
    /// while armed, nothing is taken yet and it is armed again.
    private var listenLocked: Bool {
        #if os(iOS)
        recording && !waiting && !sessionPlays
        #else
        false
        #endif
    }

    /// The input last chosen, opened again when present.
    private static let inputKey = "input"

    /// Each interface's pair last recorded, by its name: those chosen under the Audio 6's former names are dropped.
    private static func pairKey(_ input: InputChoice) -> String { "inputPair.\(input.name)" }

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
        let remembered = UserDefaults.standard.object(forKey: Self.pairKey(choice)) as? Int
        pair = min(remembered ?? Int(defaultPair(name: choice.name)), pairs.count - 1)
    }

    private var checklist: some View {
        Section {
            ForEach([
                "Clean the record.",
                "Check the stylus: clean, undamaged.",
                "Set the tracking force and anti-skate as the cartridge's maker says.",
                "Check the speed with a strobe or a test tone.",
                "Set the input level: music peaking around −12 dB.",
            ], id: \.self) { Label($0, systemImage: "checkmark.circle") }
            HStack {
                Button("Done") { checklistDone = true }
                Spacer()
                Button("Don't show again") { checklistHidden = true }
            }
            .buttonStyle(.borderless)
        } header: {
            Text("Before the first side")
        }
    }

    @ViewBuilder private var advice: some View {
        switch status?.levelAdvice {
        case .hot:
            Label("Too hot: lower the input gain, clicks can clip", systemImage: "exclamationmark.triangle")
                .foregroundStyle(.red)
        case .low where status?.quiet != true:
            Label("Very low: raise the gain", systemImage: "speaker.wave.1").foregroundStyle(.orange)
        case .good:
            Label("Good level", systemImage: "checkmark").foregroundStyle(.green)
        default:
            EmptyView()
        }
    }

    /// From −60 to 0 dB, the target zone from −18 to −6 marked.
    private func meter(_ name: String, _ db: Float) -> some View {
        LabeledContent(name) {
            GeometryReader { geometry in
                let x = { (db: Float) in geometry.size.width * CGFloat(max(0, min(1, (db + 60) / 60))) }
                ZStack(alignment: .leading) {
                    Capsule().fill(.quaternary)
                    Rectangle().fill(.green.opacity(0.25)).frame(width: x(-6) - x(-18)).offset(x: x(-18))
                    Capsule().fill(db > -3 ? .red : db > -6 ? .yellow : .green).frame(width: x(db))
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

    /// Opens the input as soon as the screen is: armed with Auto-start, else only listened to with Listen.
    private func open() {
        if library.autoStart {
            start()
        } else if library.listen {
            start(listening: true)
        }
    }

    private func start(listening: Bool = false) {
        busy = true
        Task { [id, pair, ripper = library.ripper, listen = library.listen, rate = library.sampleRate] in
            defer { busy = false }
            do {
                let device = try await AudioSession.prepare(input, listen: listen, rate: rate)
                sessionPlays = listen
                (side, peaks, drawn) = (UInt32(library.album(id)?.sides.count ?? 0), [], 0)
                try await Task.detached {
                    try listening ? ripper.listen(album: id, input: device, pair: UInt16(pair)) : ripper.start(album: id, input: device, pair: UInt16(pair))
                }.value
                self.listening = listening
                classifier = MusicClassifier(ripper: ripper)
                recording = true
                setIdleTimer(disabled: true)
            } catch {
                AudioSession.end()
                library.error = "\(error)"
            }
        }
    }

    /// Opens the input again on the input, pair, listening and auto-start chosen, while nothing was taken yet. Busy
    /// at once: choosing the pair changes it, which must not close the input a second time. The open input is closed
    /// before the pair is chosen, as the session must not change under its stream.
    private func reopen(choosingPair: Bool = false) {
        guard !busy, !recording || waiting else { return }
        busy = true
        Task {
            if waiting { await closeArmed() }
            if choosingPair { choosePair() }
            busy = false
            open()
        }
    }

    /// Closes the input of an armed recording: it made no side.
    private func closeArmed() async {
        recording = false
        listening = false
        classifier?.finish()
        classifier = nil
        _ = await library.detached { try $0.disarm() }
        status = nil
    }

    private func close() {
        busy = true
        Task {
            if waiting {
                await closeArmed()
                AudioSession.end()
            }
            dismiss()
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
