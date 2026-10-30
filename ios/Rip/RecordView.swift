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
                }
                Button(recording ? "Stop" : "Record", systemImage: recording ? "stop.fill" : "record.circle") {
                    recording ? stop() : start()
                }
                .tint(.red)
                .disabled(busy)
            }
            .navigationTitle("Record a side")
            .toolbar {
                Button("Close") { dismiss() }.disabled(recording || busy)
            }
        }
        .interactiveDismissDisabled(recording || busy)
        .onAppear { inputs = AudioSession.inputs(library.ripper) }
        .onDisappear {
            if !recording { AudioSession.end() }
            switch stopReason {
            case .silence: library.notice = "Stopped after \(library.stopAfterSilence) s of silence"
            case .lockedGroove: library.notice = "Stopped at the run-out groove"
            case nil: break
            }
        }
        .onChange(of: input) { choosePair() }
        .onChange(of: pair) { if let choice { UserDefaults.standard.set(pair, forKey: Self.pairKey(choice)) } }
        .task(id: recording) {
            while recording, !Task.isCancelled {
                let status = library.ripper.status()
                self.status = status
                classifier?.feed()
                if !status.recording {
                    stopReason = status.stopReason
                    stop()
                }
                try? await Task.sleep(for: .milliseconds(50))
            }
        }
    }

    private var choice: InputChoice? { inputs.first { $0.id == input } }

    /// Switching a running session from `.record` to `.playAndRecord` would reconfigure the input under the take.
    private var listenLocked: Bool {
        #if os(iOS)
        recording && !sessionPlays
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

    private func start() {
        busy = true
        Task { [id, pair, ripper = library.ripper, listen = library.listen, rate = library.sampleRate] in
            defer { busy = false }
            do {
                let device = try await AudioSession.prepare(input, listen: listen, rate: rate)
                sessionPlays = listen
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
