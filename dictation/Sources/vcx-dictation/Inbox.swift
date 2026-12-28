import Synchronization

/// Samples handed from the audio thread to the passes.
final class Inbox: Sendable {
    private let waiting = Mutex<[Float]>([])

    func put(_ samples: [Float]) { waiting.withLock { $0 += samples } }

    func take() -> [Float] {
        waiting.withLock { samples in
            defer { samples = [] }
            return samples
        }
    }
}
