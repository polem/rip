import SwiftUI

/// The processing chain's settings, applied as they change.
struct SoundControls: View {
    let sound: Sound
    let set: (Sound) -> Void

    var body: some View {
        Toggle("Declick", isOn: bind(\.declick))
        Toggle("Decrackle", isOn: bind(\.decrackle))
        LabeledContent("Decrackle sensitivity") { Slider(value: bind(\.decrackleSensitivity), in: 0...1) }
            .disabled(!sound.decrackle)
        Toggle("Remove rumble", isOn: bind(\.rumble))
        LabeledContent("Rumble below \(Int(sound.rumbleHz)) Hz") { Slider(value: bind(\.rumbleHz), in: 20...30, step: 1) }
            .disabled(!sound.rumble)
        Toggle("Mono bass", isOn: bind(\.monoBass))
        LabeledContent("Mono below \(Int(sound.monoBassHz)) Hz") { Slider(value: bind(\.monoBassHz), in: 80...150, step: 10) }
            .disabled(!sound.monoBass)
        Toggle("Normalise", isOn: bind(\.normalise))
        Picker("Colour", selection: bind(\.colour)) {
            ForEach([Colour.neutral, .warm, .bright, .club, .punch, .wide], id: \.self) { Text(String(describing: $0).capitalized) }
        }
        LabeledContent("Intensity") { Slider(value: bind(\.intensity), in: 0...1) }
            .disabled(sound.colour == .neutral)
        Toggle("De-ess", isOn: bind(\.deess))
        LabeledContent("De-ess depth") { Slider(value: bind(\.deessIntensity), in: 0...1) }
            .disabled(!sound.deess)
    }

    private func bind<T>(_ keyPath: WritableKeyPath<Sound, T>) -> Binding<T> {
        Binding(get: { sound[keyPath: keyPath] }, set: { value in
            var sound = sound
            sound[keyPath: keyPath] = value
            set(sound)
        })
    }
}

/// A track's own sound, else the album's.
struct TrackSoundView: View {
    @Environment(Library.self) private var library
    @Environment(\.dismiss) private var dismiss
    let id: String
    let side: Int
    let track: Int

    var body: some View {
        NavigationStack {
            if let album = library.album(id), album.sides.indices.contains(side), album.sides[side].tracks.indices.contains(track) {
                let own = album.sides[side].tracks[track].sound
                Form {
                    Toggle("Own sound", isOn: Binding(get: { own != nil }, set: { set($0 ? album.sound : nil) }))
                    if let own {
                        SoundControls(sound: own) { set($0) }
                    }
                }
                .navigationTitle("\(sideName(index: UInt32(side)))\(track + 1) sound")
                .toolbar { Button("Done") { dismiss() } }
            }
        }
    }

    private func set(_ sound: Sound?) {
        library.change { try $0.setSound(album: id, track: TrackIndex(side: UInt32(side), track: UInt32(track)), sound: sound) }
    }
}
