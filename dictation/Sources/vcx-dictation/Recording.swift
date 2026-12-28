import AVFoundation
import LiveText

/// A sound file played into the inbox at the pace it was spoken, in place of the microphone: checks need no microphone.
struct Recording {
    private static let chunkSeconds = 0.1
    let samples: [Float]

    init(_ path: String) throws {
        let file = try AVAudioFile(forReading: URL(fileURLWithPath: path))
        guard file.fileFormat.sampleRate == Double(Stretch.sampleRate), file.fileFormat.channelCount == 1,
              let buffer = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: AVAudioFrameCount(file.length))
        else { throw CocoaError(.fileReadCorruptFile) }
        try file.read(into: buffer)
        samples = Array(UnsafeBufferPointer(start: buffer.floatChannelData![0], count: Int(buffer.frameLength)))
    }

    func play(into inbox: Inbox) async {
        let size = Int(Self.chunkSeconds * Double(Stretch.sampleRate))
        for start in stride(from: 0, to: samples.count, by: size) {
            inbox.put(Array(samples[start..<min(start + size, samples.count)]))
            try? await Task.sleep(for: .seconds(Self.chunkSeconds))
        }
    }
}
