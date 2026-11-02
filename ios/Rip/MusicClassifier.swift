import AVFAudio
import SoundAnalysis

/// Classifies a recording's sound as it comes with the system's sound classifier, and pushes the probability of
/// music in each second to the ripper, which then ends the recording on its lead-out and confirms its gaps.
final class MusicClassifier: NSObject, SNResultsObserving, @unchecked Sendable {
    private let ripper: Ripper
    private let failed: @Sendable (any Error) -> Void
    /// The analyzer is used on this queue only.
    private let queue = DispatchQueue(label: "dev.rip.music")
    private var analyzer: SNAudioStreamAnalyzer?
    private var started = false

    /// `failed` without the classifier: the ripper then stops and splits on its levels alone, as on Android.
    init(ripper: Ripper, failed: @escaping @Sendable (any Error) -> Void) {
        (self.ripper, self.failed) = (ripper, failed)
    }

    /// Classifies the sound recorded since last called, off the caller's thread.
    func feed() {
        queue.async { [self] in
            let analysis = ripper.analysis()
            guard analysis.rate > 0, !analysis.samples.isEmpty,
                  let format = AVAudioFormat(standardFormatWithSampleRate: Double(analysis.rate), channels: 1),
                  let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(analysis.samples.count))
            else { return }
            if !started {
                started = true
                analyzer = makeAnalyzer(format)
            }
            buffer.frameLength = buffer.frameCapacity
            analysis.samples.withUnsafeBufferPointer {
                buffer.floatChannelData![0].update(from: $0.baseAddress!, count: $0.count)
            }
            analyzer?.analyze(buffer, atAudioFramePosition: AVAudioFramePosition(analysis.start))
        }
    }

    func finish() {
        queue.async { [self] in
            analyzer?.completeAnalysis()
            analyzer = nil
        }
    }

    /// Three-second windows a second apart: shorter ones heard a lead-out's crackle as music half the time.
    private func makeAnalyzer(_ format: AVAudioFormat) -> SNAudioStreamAnalyzer? {
        let analyzer = SNAudioStreamAnalyzer(format: format)
        do {
            let request = try SNClassifySoundRequest(classifierIdentifier: .version1)
            request.windowDuration = CMTime(seconds: 3, preferredTimescale: 48_000)
            request.overlapFactor = 2.0 / 3.0
            try analyzer.add(request, withObserver: self)
            return analyzer
        } catch {
            failed(error)
            return nil
        }
    }

    func request(_ request: SNRequest, didProduce result: SNResult) {
        guard let result = result as? SNClassificationResult,
              let music = result.classification(forIdentifier: "music")
        else { return }
        let range = result.timeRange
        ripper.pushMusic(seconds: range.start.seconds + range.duration.seconds / 2, probability: Float(music.confidence))
    }
}
