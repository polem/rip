import AudioToolbox
import Foundation

/// Exports through AudioToolbox's FLAC and ALAC encoders.
final class AudioToolboxEncoder: NativeEncoder {
    func encode(format: Format, wav: String) throws -> Data {
        try encodeLossless(wav: URL(filePath: wav), flac: format == .flac)
    }
}

/// The 24-bit stereo WAV at `wav` encoded as FLAC or ALAC at its rate, every sample kept.
func encodeLossless(wav: URL, flac: Bool) throws -> Data {
    var input: ExtAudioFileRef?
    try check(ExtAudioFileOpenURL(wav as CFURL, &input))
    defer { ExtAudioFileDispose(input!) }
    var source = AudioStreamBasicDescription()
    var size = UInt32(MemoryLayout<AudioStreamBasicDescription>.size)
    try check(ExtAudioFileGetProperty(input!, kExtAudioFileProperty_FileDataFormat, &size, &source))
    // FLAC takes ALAC's source bit-depth flags.
    var encoded = AudioStreamBasicDescription(mSampleRate: source.mSampleRate, mFormatID: flac ? kAudioFormatFLAC : kAudioFormatAppleLossless,
                                              mFormatFlags: kAppleLosslessFormatFlag_24BitSourceData, mBytesPerPacket: 0, mFramesPerPacket: 0,
                                              mBytesPerFrame: 0, mChannelsPerFrame: 2, mBitsPerChannel: 0, mReserved: 0)
    try check(AudioFormatGetProperty(kAudioFormatProperty_FormatInfo, 0, nil, &size, &encoded))
    let output = URL.temporaryDirectory.appending(path: "\(UUID().uuidString).\(flac ? "flac" : "m4a")")
    defer { try? FileManager.default.removeItem(at: output) }
    var file: ExtAudioFileRef?
    try check(ExtAudioFileCreateWithURL(output as CFURL, flac ? kAudioFileFLACType : kAudioFileM4AType, &encoded, nil,
                                        AudioFileFlags.eraseFile.rawValue, &file))
    // Read into the high bits of 32 and written back from them, 24-bit samples go through unrounded.
    var client = AudioStreamBasicDescription(mSampleRate: source.mSampleRate, mFormatID: kAudioFormatLinearPCM,
                                             mFormatFlags: kAudioFormatFlagIsSignedInteger | kAudioFormatFlagIsPacked, mBytesPerPacket: 8,
                                             mFramesPerPacket: 1, mBytesPerFrame: 8, mChannelsPerFrame: 2, mBitsPerChannel: 32, mReserved: 0)
    let copied = Result {
        try check(ExtAudioFileSetProperty(input!, kExtAudioFileProperty_ClientDataFormat, size, &client))
        try check(ExtAudioFileSetProperty(file!, kExtAudioFileProperty_ClientDataFormat, size, &client))
        var samples = [Int32](repeating: 0, count: 2 * 4096)
        while try samples.withUnsafeMutableBytes({ bytes in
            var buffers = AudioBufferList(mNumberBuffers: 1, mBuffers: AudioBuffer(mNumberChannels: 2, mDataByteSize: UInt32(bytes.count), mData: bytes.baseAddress))
            var frames = UInt32(bytes.count / 8)
            try check(ExtAudioFileRead(input!, &frames, &buffers))
            try check(ExtAudioFileWrite(file!, frames, &buffers))
            return frames > 0
        }) {}
    }
    // Disposing writes the file's last packets and headers.
    let disposed = ExtAudioFileDispose(file!)
    try copied.get()
    try check(disposed)
    return try Data(contentsOf: output)
}

private func check(_ status: OSStatus) throws {
    guard status == noErr else { throw NSError(domain: NSOSStatusErrorDomain, code: Int(status)) }
}
