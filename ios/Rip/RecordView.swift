import SwiftUI

struct RecordView: View {
    @Environment(Library.self) private var library
    @Environment(Recorder.self) private var recorder
    @Environment(\.dismiss) private var dismiss
    let id: String
    @State private var readingLabel = false
    @State private var nextSideListed: Bool?
    @AppStorage("checklistHidden") private var checklistHidden = false
    @State private var checklistDone = false
    @State private var renaming = false
    @State private var pairName = ""

    var body: some View {
        @Bindable var library = library
        let fixed = recorder.taking || recorder.busy
        Form {
            if !checklistHidden, !checklistDone, library.album(id)?.sides.isEmpty == true {
                checklist
            }
            Picker("Input", selection: Binding(get: { recorder.input }, set: { recorder.choose(input: $0) })) {
                Text("Default").tag(String?.none)
                ForEach(recorder.inputs) { Text($0.name).tag(String?.some($0.id)) }
            }
            .disabled(fixed)
            if recorder.pairs.count > 1 {
                Picker("Channels", selection: Binding(get: { recorder.pair }, set: { recorder.choose(pair: $0) })) {
                    ForEach(recorder.pairs.indices, id: \.self) { Text(recorder.pairs[$0]).tag($0) }
                }
                .disabled(fixed)
                HStack {
                    Button("Rename…") {
                        pairName = recorder.pairs[recorder.pair]
                        renaming = true
                    }
                    if recorder.renamed(pair: recorder.pair) {
                        Spacer()
                        Button("Reset name") { recorder.rename(pair: recorder.pair, to: nil) }
                    }
                }
                .buttonStyle(.borderless)
                .alert("Rename these channels", isPresented: $renaming) {
                    TextField("Name", text: $pairName)
                    Button("Rename") { recorder.rename(pair: recorder.pair, to: pairName) }
                    Button("Cancel", role: .cancel) {}
                }
            }
            if let choice = recorder.choice, let letter = phonoInput(name: choice.name, pair: UInt16(recorder.pair)) {
                Label("Set input \(letter) to Phono in the interface's settings", systemImage: "info.circle")
            }
            Section {
                if let status = recorder.status, !status.armed {
                    HStack(alignment: .firstTextBaseline) {
                        Text(duration(frames: status.frames, rate: status.rate))
                            .font(.system(size: 44, weight: .bold))
                            .monospacedDigit()
                        Spacer()
                        Text("\((Double(status.rate) / 1000).formatted()) kHz · 24-bit").font(.footnote).foregroundStyle(.secondary)
                    }
                    if !recorder.peaks.isEmpty { waveform(status.tracks) }
                }
                VStack(alignment: .leading, spacing: 8) {
                    meter("L", recorder.status?.leftDb ?? -90)
                    meter("R", recorder.status?.rightDb ?? -90)
                    advice
                }
            } footer: {
                Text("Music should peak around −12 dB, in the marked zone. Listen plays the input on the current output while recording: wired or USB headphones hear it without delay.")
            }
            .listRowSeparator(.hidden)
            Section {
                Toggle("Auto-start", isOn: $library.autoStart).disabled(fixed)
            } footer: {
                Text("Waits for the record: recording starts when the needle drops, with the 10 s before it.")
            }
            if recorder.status?.armed != false || readingLabel, let album = library.album(id) {
                LabelPhoto(id: id, side: sideName(index: UInt32(album.sides.count)), listed: nextSideListed, reading: $readingLabel)
            }
            if let status = recorder.status, status.armed {
                if status.noSignal {
                    Label("No signal on this input — check the interface and pair", systemImage: "exclamationmark.triangle")
                        .foregroundStyle(.orange)
                } else if !recorder.listening {
                    Label("Waiting for the record…", systemImage: "hourglass")
                }
            } else if let status = recorder.status {
                if library.sampleRate != 0, status.rate != UInt32(library.sampleRate) {
                    Label("Recording at \(status.rate) Hz: the input or the audio route has no \(library.sampleRate) Hz", systemImage: "info.circle")
                }
                if status.dropped > 0 || status.errors > 0 {
                    Label("\(status.dropped) frames lost, \(status.errors) errors: this take has gaps", systemImage: "exclamationmark.triangle")
                        .foregroundStyle(.red)
                }
                if status.quiet {
                    Label("Very low level: is the input set to Phono?", systemImage: "speaker.slash")
                        .foregroundStyle(.orange)
                }
                if !recorder.peaks.isEmpty {
                    Section {
                        ForEach(status.tracks.indices, id: \.self) { trackRow(status, $0) }
                            .listRowInsets(EdgeInsets(top: 0, leading: 16, bottom: 0, trailing: 16))
                    } header: {
                        Text("Tracks").font(.title3.bold()).foregroundStyle(Color.primary).textCase(nil)
                    } footer: {
                        Text("Cuts and names may still change until the side is stopped.")
                    }
                }
            }
        }
        .safeAreaInset(edge: .bottom) { dock }
        .task(id: library.album(id)) { nextSideListed = library.run { try library.ripper.nextSideListed(album: id) } }
        #if os(iOS)
        .toolbar {
            if recorder.recording {
                ToolbarItem(placement: .principal) {
                    HStack(spacing: 8) {
                        Circle().fill(.tint).frame(width: 8, height: 8)
                        Text(stops ? "Recording side \(sideName(index: recorder.side))" : "Waiting for the record…").font(.subheadline.bold())
                    }
                    .padding(.horizontal, 14)
                    .frame(height: 32)
                    .glass(in: Capsule())
                }
            }
        }
        #endif
        .navigationTitle("Record a side")
        .onAppear { recorder.show(id) }
        .onDisappear { recorder.leave() }
        .onChange(of: library.listen) { recorder.reopen() }
        .onChange(of: library.autoStart) { recorder.reopen() }
        .onChange(of: recorder.stops) { dismiss() }
    }

    private var stops: Bool { recorder.recording && !recorder.listening && !recorder.waiting }

    /// Listening and the record button, floating over the form; on a Mac, in a bar under it.
    private var dock: some View {
        @Bindable var library = library
        let disabled = recorder.busy || (readingLabel && !recorder.recording)
        #if os(macOS)
        let height: CGFloat = 36
        #else
        let height: CGFloat = 56
        #endif
        return HStack {
            Toggle(isOn: $library.listen) { Label("Listen", systemImage: "headphones") }
                .font(.subheadline.weight(.semibold))
                .fixedSize()
            Spacer()
            Button {
                if stops {
                    recorder.stop()
                } else if recorder.recording {
                    recorder.begin()
                } else {
                    recorder.start()
                }
            } label: {
                Label(stops ? "Stop" : recorder.waiting && !recorder.listening ? "Record now" : "Record", systemImage: stops ? "stop.fill" : "record.circle")
                    .font(.callout.bold())
                    .foregroundStyle(.white)
                    .padding(.horizontal, 24)
                    .frame(height: height)
                    .background(.tint, in: Capsule())
                    .shadow(color: .accentColor.opacity(0.25), radius: 6, y: 4)
            }
            .buttonStyle(.plain)
            .disabled(disabled)
            .opacity(disabled ? 0.5 : 1)
        }
        #if os(macOS)
        .controlSize(.small)
        .padding(.horizontal, 20)
        .frame(height: 64)
        .background(.bar)
        .overlay(alignment: .top) { Divider() }
        #else
        .padding(.leading, 24)
        .padding(.trailing, 8)
        .frame(height: 72)
        .glass(in: Capsule())
        .padding(.horizontal, 20)
        #endif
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
        switch recorder.status?.levelAdvice {
        case .hot:
            Label("Too hot: lower the input gain, clicks can clip", systemImage: "exclamationmark.triangle")
                .foregroundStyle(.red)
        case .low where recorder.status?.quiet != true:
            Label("Very low: raise the gain", systemImage: "speaker.wave.1").foregroundStyle(.orange)
        case .good:
            Label("Good level", systemImage: "checkmark").foregroundStyle(.green)
        default:
            EmptyView()
        }
    }

    /// From −60 to 0 dB, the target zone from −18 to −6 marked.
    private func meter(_ name: String, _ db: Float) -> some View {
        HStack(spacing: 8) {
            Text(name).font(.caption.bold()).foregroundStyle(.secondary).frame(width: 12, alignment: .leading)
            GeometryReader { geometry in
                let x = { (db: Float) in geometry.size.width * CGFloat(max(0, min(1, (db + 60) / 60))) }
                ZStack(alignment: .leading) {
                    Capsule().fill(.quaternary)
                    Rectangle().fill(.green.opacity(0.25)).frame(width: x(-6) - x(-18)).offset(x: x(-18))
                    Capsule().fill(db > -3 ? .red : db > -6 ? .yellow : .green).frame(width: x(db))
                }
            }
            .frame(height: 6)
            Text(db <= -90 ? "−∞" : String(format: "%.0f", db)).font(.caption).monospacedDigit().foregroundStyle(.secondary)
                .frame(width: 28, alignment: .trailing)
        }
    }

    private func waveform(_ tracks: [Track]) -> some View {
        Waveform(peaks: recorder.peaks,
                 cuts: tracks.dropFirst().filter { $0.start < recorder.drawn }.map { Double($0.start) / Double(recorder.drawn) })
            .frame(height: 64)
    }

    private func trackRow(_ status: Status, _ index: Int) -> some View {
        let track = status.tracks[index]
        let playing = index == status.tracks.count - 1 && status.recording
        let length = duration(frames: track.end > track.start ? track.end - track.start : 0, rate: status.rate)
        return SongRow(title: track.title.isEmpty ? "Track \(index + 1)" : track.title,
                       subtitle: "\(sideName(index: recorder.side))\(index + 1) · \(length)") {
            AsyncImage(url: library.album(id).flatMap(library.cover)) { $0.resizable().scaledToFill() } placeholder: { Cover(image: nil) }
        } trailing: {
            if playing {
                Text("Recording").font(.footnote.weight(.semibold)).foregroundStyle(.tint)
            } else {
                Tempo(bpm: track.bpm, key: track.key)
            }
        }
    }
}
