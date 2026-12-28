@preconcurrency import AVFoundation
import LiveText

/// The Mac's default input, as 16 kHz mono samples.
final class Microphone {
    enum Problem: Error, CustomStringConvertible {
        case refused, missing

        var description: String {
            switch self {
            case .refused: "VCX may not use the microphone: allow it in System Settings, Privacy & Security, Microphone."
            case .missing: "No microphone was found."
            }
        }
    }

    private static let bufferFrames: AVAudioFrameCount = 4096
    private let engine = AVAudioEngine()

    func start(into inbox: Inbox) async throws {
        guard await AVCaptureDevice.requestAccess(for: .audio) else { throw Problem.refused }
        let input = engine.inputNode, format = input.outputFormat(forBus: 0)
        let wanted = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: Double(Stretch.sampleRate), channels: 1, interleaved: false)!
        guard format.sampleRate > 0, let converter = AVAudioConverter(from: format, to: wanted) else { throw Problem.missing }
        input.installTap(onBus: 0, bufferSize: Self.bufferFrames, format: format) { buffer, _ in
            inbox.put(Self.convert(buffer, with: converter, to: wanted))
        }
        engine.prepare()
        try engine.start()
    }

    func stop() {
        // Naming the input node of an engine never started opens the microphone.
        guard engine.isRunning else { return }
        engine.stop()
        engine.inputNode.removeTap(onBus: 0)
    }

    private static func convert(_ buffer: AVAudioPCMBuffer, with converter: AVAudioConverter, to format: AVAudioFormat) -> [Float] {
        let frames = AVAudioFrameCount(Double(buffer.frameLength) * format.sampleRate / buffer.format.sampleRate) + 1
        guard let output = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frames) else { return [] }
        nonisolated(unsafe) var given = false
        converter.convert(to: output, error: nil) { _, status in
            // "No data now", never "end of stream": the converter keeps its state from one buffer to the next.
            status.pointee = given ? .noDataNow : .haveData
            defer { given = true }
            return given ? nil : buffer
        }
        return Array(UnsafeBufferPointer(start: output.floatChannelData![0], count: Int(output.frameLength)))
    }
}
