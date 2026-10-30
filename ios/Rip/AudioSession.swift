import AVFAudio

struct InputChoice: Identifiable, Hashable {
    let id: String
    let name: String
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
        return (session.availableInputs ?? []).map { InputChoice(id: $0.uid, name: $0.portName) }
        #else
        return ((try? ripper.inputs()) ?? []).map { InputChoice(id: $0.id, name: $0.name) }
        #endif
    }

    /// Readies `input` and returns the id cpal opens it by, none for the system's default.
    static func prepare(_ input: String?) async throws -> String? {
        guard await AVAudioApplication.requestRecordPermission() else { throw MicrophoneDenied() }
        #if os(iOS)
        let session = AVAudioSession.sharedInstance()
        // Measurement: no gain control nor voice processing on the record.
        try session.setCategory(.record, mode: .measurement)
        if let port = session.availableInputs?.first(where: { $0.uid == input }) { try session.setPreferredInput(port) }
        try session.setPreferredSampleRate(96_000)
        // Before cpal opens it: it only sees the session's current route and rate.
        try session.setActive(true)
        try session.setPreferredInputNumberOfChannels(min(2, session.maximumInputNumberOfChannels))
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
