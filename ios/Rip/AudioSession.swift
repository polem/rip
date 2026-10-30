import AVFAudio

struct InputChoice: Identifiable, Hashable {
    let id: String
    let name: String
    /// On iOS, known once the session opens it: see `AudioSession.channels`.
    let channels: Int
}

struct MicrophoneDenied: LocalizedError {
    var errorDescription: String? { "Rip may not use the microphone: allow it in Settings." }
}

/// The inputs to record from, and the system made ready to record one untouched.
@MainActor enum AudioSession {
    static func inputs(_ ripper: Ripper) -> [InputChoice] {
        #if os(iOS)
        // iOS has one input, the session's route: the interface is chosen there, not in cpal.
        let session = AVAudioSession.sharedInstance()
        try? session.setCategory(.record, mode: .measurement)
        return (session.availableInputs ?? []).map { InputChoice(id: $0.uid, name: $0.portName, channels: 0) }
        #else
        return ((try? ripper.inputs()) ?? []).map { InputChoice(id: $0.id, name: $0.name, channels: Int($0.channels)) }
        #endif
    }

    /// How many channels `input` has: on iOS, the session is left active on it with all of them.
    static func channels(_ input: InputChoice) throws -> Int {
        #if os(iOS)
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(.record, mode: .measurement)
        if let port = session.availableInputs?.first(where: { $0.uid == input.id }) { try session.setPreferredInput(port) }
        try session.setActive(true)
        try session.setPreferredInputNumberOfChannels(session.maximumInputNumberOfChannels)
        return session.inputNumberOfChannels
        #else
        return input.channels
        #endif
    }

    /// Readies `input`, and the output to `listen` to it on, and returns the id cpal opens it by, none for the
    /// system's default.
    /// `rate` is asked of the session, 0 for its best up to 96 kHz: cpal opens the input at the one it gets.
    static func prepare(_ input: String?, listen: Bool, rate: Int) async throws -> String? {
        guard await AVAudioApplication.requestRecordPermission() else { throw MicrophoneDenied() }
        #if os(iOS)
        let session = AVAudioSession.sharedInstance()
        // Measurement: no gain control nor voice processing on the record. Listening, no Bluetooth nor speaker: only
        // wired or USB headphones hear it soon enough.
        try session.setCategory(listen ? .playAndRecord : .record, mode: .measurement)
        // None clears the interface `channels` may have preferred.
        try session.setPreferredInput(session.availableInputs?.first { $0.uid == input })
        try session.setPreferredSampleRate(Double(rate == 0 ? 96_000 : rate))
        // Before cpal opens it: it only sees the session's current route, rate and channels, every one of them for
        // the pair chosen.
        try session.setActive(true)
        try session.setPreferredInputNumberOfChannels(session.maximumInputNumberOfChannels)
        return nil
        #else
        return input
        #endif
    }

    /// Readies the system to play a take at its own rate: cpal opens the output at the session's.
    static func preparePlayback(rate: UInt32) throws {
        #if os(iOS)
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(.playback)
        try session.setPreferredSampleRate(Double(rate))
        try session.setActive(true)
        #endif
    }

    static func end() {
        #if os(iOS)
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        #endif
    }
}
