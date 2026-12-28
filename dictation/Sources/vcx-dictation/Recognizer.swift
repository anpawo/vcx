import FluidAudio
import LiveText

/// Parakeet v3 on the Neural Engine: French, English and 23 other languages, each kept as spoken.
struct Recognizer {
    /// The model refuses less than this.
    private static let shortestSamples = Stretch.sampleRate

    private let manager: AsrManager

    /// Downloads the model the first time; `progress` goes from 0 to 1 meanwhile.
    init(progress: @escaping @Sendable (Double) -> Void) async throws {
        let models = try await AsrModels.downloadAndLoad(version: .v3, progressHandler: { progress($0.fractionCompleted) })
        manager = AsrManager(config: .default)
        try await manager.loadModels(models)
    }

    func hear(_ samples: [Float]) async throws -> Hearing {
        var state = TdtDecoderState.make(decoderLayers: await manager.decoderLayerCount)
        let padding = [Float](repeating: 0, count: max(0, Self.shortestSamples - samples.count))
        let result = try await manager.transcribe(samples + padding, decoderState: &state)
        let tokens = (result.tokenTimings ?? []).map {
            Hearing.Token($0.token.replacing("\u{2581}", with: " "), start: $0.startTime, end: $0.endTime)
        }
        return Hearing(text: result.text, confidence: result.confidence, tokens: tokens)
    }
}
