/// One pass of the speech model over a stretch of audio.
public struct Hearing: Sendable, Equatable {
    public struct Token: Sendable, Equatable {
        public let text: String
        public let start: Double
        public let end: Double

        public init(_ text: String, start: Double, end: Double) {
            (self.text, self.start, self.end) = (text, start, end)
        }
    }

    public let text: String
    public let confidence: Float
    /// Timed from the start of the stretch; joined, they spell `text`.
    public let tokens: [Token]

    public init(text: String, confidence: Float, tokens: [Token] = []) {
        (self.text, self.confidence, self.tokens) = (text, confidence, tokens)
    }

    var words: [String] {
        text.lowercased().split { !$0.isLetter && !$0.isNumber }.map(String.init)
    }

    /// The share of `earlier`'s words heard again, in order; 1 when there were none.
    func agreement(with earlier: Hearing) -> Double {
        let (old, new) = (earlier.words, words)
        guard !old.isEmpty else { return 1 }
        var row = [Int](repeating: 0, count: new.count + 1)
        for word in old {
            var diagonal = 0
            for (at, other) in new.enumerated() {
                let above = row[at + 1]
                row[at + 1] = word == other ? diagonal + 1 : max(above, row[at])
                diagonal = above
            }
        }
        return Double(row[new.count]) / Double(old.count)
    }
}
