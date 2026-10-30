import SwiftUI

struct RecordView: View {
    @Environment(Library.self) private var library
    @Environment(\.dismiss) private var dismiss
    let id: String
    @State private var inputs: [InputChoice] = []
    @State private var input: String?
    @State private var recording = false
    @State private var busy = false
    @State private var status: Status?

    var body: some View {
        NavigationStack {
            Form {
                Picker("Input", selection: $input) {
                    Text("Default").tag(String?.none)
                    ForEach(inputs) { Text($0.name).tag(String?.some($0.id)) }
                }
                .disabled(recording)
                Section {
                    meter("L", status?.leftDb ?? -90)
                    meter("R", status?.rightDb ?? -90)
                } footer: {
                    Text("Keep the loudest passages under −1 dB.")
                }
                if let status {
                    LabeledContent("Time", value: duration(frames: status.frames, rate: status.rate))
                    LabeledContent("Rate", value: "\(status.rate) Hz · 24-bit")
                    if status.dropped > 0 || status.errors > 0 {
                        Label("\(status.dropped) frames lost, \(status.errors) errors: this take has gaps", systemImage: "exclamationmark.triangle")
                            .foregroundStyle(.red)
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
        .task(id: recording) {
            while recording, !Task.isCancelled {
                let status = library.ripper.status()
                self.status = status
                if !status.recording { stop() }
                try? await Task.sleep(for: .milliseconds(50))
            }
        }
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
        Task { [id, ripper = library.ripper] in
            defer { busy = false }
            do {
                let device = try await AudioSession.prepare(input)
                try await Task.detached { try ripper.start(album: id, input: device) }.value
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
        Task {
            await library.changeDetached { try $0.stop() }
            AudioSession.end()
            dismiss()
        }
    }

    private func setIdleTimer(disabled: Bool) {
        #if os(iOS)
        UIApplication.shared.isIdleTimerDisabled = disabled
        #endif
    }
}
