@preconcurrency import AVFoundation
import LiveText

/// The Mac's microphone, as 16 kHz mono samples. Asked of the device itself: AVAudioEngine hands over its first sound
/// 0.4 s after the start, the device 0.05 s, and he speaks at once.
final class Microphone {
    enum Problem: Error, CustomStringConvertible {
        case refused, missing

        var description: String {
            switch self {
            case .refused: "The microphone is not allowed: turn it on in System Settings, Privacy & Security, Microphone."
            case .missing: "No microphone was found."
            }
        }
    }

    private let queue = DispatchQueue(label: "vcx-dictation.microphone")
    private var listening: (device: AudioDeviceID, reader: AudioDeviceIOProcID)?

    func start(into inbox: Inbox) async throws {
        guard await AVCaptureDevice.requestAccess(for: .audio) else { throw Problem.refused }
        let wanted = AVAudioFormat(standardFormatWithSampleRate: Double(Stretch.sampleRate), channels: 1)!
        guard let device = InputDevice.toDictate(), let rate = device.format?.mSampleRate,
              let mono = AVAudioFormat(standardFormatWithSampleRate: rate, channels: 1),
              let converter = AVAudioConverter(from: mono, to: wanted) else { throw Problem.missing }
        var reader: AudioDeviceIOProcID?
        AudioDeviceCreateIOProcIDWithBlock(&reader, device.id, queue) { _, input, _, _, _ in
            guard let heard = Self.firstChannel(of: input, as: mono) else { return }
            inbox.put(Self.convert(heard, with: converter, to: wanted))
        }
        guard let reader, AudioDeviceStart(device.id, reader) == noErr else { throw Problem.missing }
        listening = (device.id, reader)
    }

    func stop() {
        guard let (device, reader) = listening else { return }
        AudioDeviceStop(device, reader)
        AudioDeviceDestroyIOProcID(device, reader)
        listening = nil
    }

    /// Devices hand over 32-bit floats, their channels side by side.
    private static func firstChannel(of input: UnsafePointer<AudioBufferList>, as format: AVAudioFormat) -> AVAudioPCMBuffer? {
        let heard = input.pointee.mBuffers, channels = max(1, Int(heard.mNumberChannels))
        let frames = Int(heard.mDataByteSize) / MemoryLayout<Float>.size / channels
        guard frames > 0, let samples = heard.mData?.assumingMemoryBound(to: Float.self),
              let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(frames)) else { return nil }
        buffer.frameLength = AVAudioFrameCount(frames)
        for frame in 0..<frames { buffer.floatChannelData![0][frame] = samples[frame * channels] }
        return buffer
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
