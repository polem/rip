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

/// The inputs to record from, and the system made ready to record one untouched while music plays.
@MainActor enum AudioSession {
    /// A side is being recorded or waited for: the session is the recording's.
    private(set) static var capturing = false
    /// Rip's music player has a song: the session stays active for it.
    static var playing = false

    static func inputs(_ ripper: Ripper) -> [InputChoice] {
        #if os(iOS)
        // iOS has one input, the session's route: the interface is chosen there, not in cpal.
        let session = AVAudioSession.sharedInstance()
        try? record(session)
        return (session.availableInputs ?? []).map { InputChoice(id: $0.uid, name: $0.portName, channels: 0) }
        #else
        return ((try? ripper.inputs()) ?? []).map { InputChoice(id: $0.id, name: $0.name, channels: Int($0.channels)) }
        #endif
    }

    /// How many channels `input` has: on iOS, the session is left active on it with all of them.
    static func channels(_ input: InputChoice) throws -> Int {
        #if os(iOS)
        let session = AVAudioSession.sharedInstance()
        try record(session)
        if let port = session.availableInputs?.first(where: { $0.uid == input.id }) { try session.setPreferredInput(port) }
        try session.setActive(true)
        try session.setPreferredInputNumberOfChannels(session.maximumInputNumberOfChannels)
        return session.inputNumberOfChannels
        #else
        return input.channels
        #endif
    }

    /// Readies `input`, and returns the id cpal opens it by, none for the system's default.
    /// `rate` is asked of the session, 0 for its best up to 96 kHz: cpal opens the input at the one it gets, which
    /// the output route may decide, AirPods' 48 kHz.
    static func prepare(_ input: String?, rate: Int) async throws -> String? {
        guard await AVAudioApplication.requestRecordPermission() else { throw MicrophoneDenied() }
        capturing = true
        #if os(iOS)
        let session = AVAudioSession.sharedInstance()
        try record(session)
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

    #if os(iOS)
    /// Measurement: no gain control nor voice processing on the take. Play and record with A2DP, mixed with others:
    /// Rip's player or another app's plays on AirPods, the speaker or the interface while the input records. No
    /// `.allowBluetooth`: the AirPods' microphone (HFP) never becomes the input.
    private static func record(_ session: AVAudioSession) throws {
        try session.setCategory(.playAndRecord, mode: .measurement, options: [.allowBluetoothA2DP, .mixWithOthers, .defaultToSpeaker])
    }
    #endif

    /// Readies the system to play a take at its own rate: cpal opens the output at the session's.
    static func preparePlayback(rate: UInt32) throws {
        #if os(iOS)
        guard !capturing else { throw RecordingInProgress() }
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(.playback)
        try session.setPreferredSampleRate(Double(rate))
        try session.setActive(true)
        #endif
    }

    /// Readies the system for the music player, leaving a recording's session as it is.
    static func preparePlayer() {
        playing = true
        #if os(iOS)
        guard !capturing else { return }
        let session = AVAudioSession.sharedInstance()
        try? session.setCategory(.playback)
        try? session.setActive(true)
        #endif
    }

    /// The input is closed.
    static func endCapture() {
        capturing = false
        end()
    }

    /// Releases the session unless a recording or the music player holds it: the player's goes back to playback.
    static func end() {
        #if os(iOS)
        guard !capturing else { return }
        let session = AVAudioSession.sharedInstance()
        if playing {
            try? session.setCategory(.playback)
        } else {
            try? session.setActive(false, options: .notifyOthersOnDeactivation)
        }
        #endif
    }
}

struct RecordingInProgress: LocalizedError {
    var errorDescription: String? { "A side is being recorded." }
}
