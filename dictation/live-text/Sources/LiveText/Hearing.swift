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

    /// Without the first words that only repeat the end of `written`, when they are heard from the very start.
    func dropping(repeated written: String) -> Hearing {
        guard let first = tokens.first, first.start < Self.seamSeconds else { return self }
        let ranges = wordRanges, heard = ranges.map { Self.bare(tokens[$0].map(\.text).joined()) }
        let before = written.split(separator: " ").suffix(Self.seamWords).map(Self.bare)
        let most = min(before.count, heard.count)
        guard let repeated = (0..<most).map({ most - $0 }).first(where: { before.suffix($0) == heard.prefix($0) }) else { return self }
        let left = tokens[(ranges[repeated - 1].upperBound)...]
        return Hearing(text: String(left.map(\.text).joined().drop { $0 == " " }), confidence: confidence, tokens: Array(left))
    }

    /// With the words of `earlier` that end before this pass starts: the model skipped them.
    func keeping(startOf earlier: Hearing) -> Hearing {
        guard let first = tokens.first else { return self }
        let ends = earlier.tokens.indices.filter { $0 + 1 == earlier.tokens.count || earlier.tokens[$0 + 1].text.hasPrefix(" ") }
        guard let end = ends.last(where: { earlier.tokens[$0].end <= first.start }) else { return self }
        let start = earlier.tokens[...end], text = Self.spell(start), rest = Self.spell(tokens[...])
        // The two passes do not time a word alike: the one they meet on may be in both.
        let twice = Self.bare(text.split(separator: " ").last ?? "") == Self.bare(rest.split(separator: " ").first ?? "")
        let kept = twice ? start[..<(start.lastIndex { $0.text.hasPrefix(" ") } ?? 0)] : start
        guard !kept.isEmpty else { return self }
        return Hearing(text: Self.spell(kept) + " " + rest, confidence: confidence, tokens: kept + tokens)
    }

    /// With the words only `raised` has, a hearing of the same audio with its `whispers` made louder: a few words there,
    /// between two that follow each other here, or before the first one.
    func adding(whispered raised: Hearing, in whispers: [Range<Double>]) -> Hearing {
        let here = wordRanges, there = raised.wordRanges
        let word = { (hearing: Hearing, range: Range<Int>) in Self.bare(hearing.tokens[range].map(\.text).joined()) }
        let whispered = { (at: Int) in
            let start = raised.tokens[there[at].lowerBound].start
            return whispers.contains { $0.lowerBound - Self.whisperMargin <= start && start <= $0.upperBound }
        }
        var tokens = tokens
        for next in here.indices.reversed() {
            for found in there.indices where word(raised, there[found]) == word(self, here[next]) && abs(raised.tokens[there[found].lowerBound].start - self.tokens[here[next].lowerBound].start) <= Self.sameWordSeconds {
                let added = (0..<found).reversed().prefix { whispered($0) && (next == 0 || word(raised, there[$0]) != word(self, here[next - 1])) }
                guard let first = added.last, added.count <= Self.whisperedWords else { continue }
                if next == 0 {
                    guard first == 0 else { continue }
                    tokens.replaceSubrange(here[0], with: raised.tokens[..<there[found].upperBound])
                } else {
                    guard first > 0, word(raised, there[first - 1]) == word(self, here[next - 1]) else { continue }
                    tokens.replaceSubrange(here[next - 1].lowerBound..<here[next].upperBound, with: raised.tokens[there[first - 1].lowerBound..<there[found].upperBound])
                }
                return Hearing(text: Self.spell(tokens[...]), confidence: confidence, tokens: tokens)
            }
        }
        return self
    }

    /// The tokens of each word, its punctuation with it.
    private var wordRanges: [Range<Int>] {
        let starts = tokens.indices.filter { $0 == 0 || tokens[$0].text.hasPrefix(" ") } + [tokens.count]
        return zip(starts, starts.dropFirst()).map { $0..<$1 }
    }

    static func spell(_ tokens: ArraySlice<Token>) -> String {
        let text = tokens.map(\.text).joined()
        return String(text.drop { $0 == " " }.reversed().drop { $0 == " " }.reversed())
    }

    /// A stretch cut between two close words can start a little early, on the words already written: 0 to 0.1 s in, where
    /// a word said again after them comes later.
    private static let seamSeconds = 0.15
    /// The model times a word up to this early.
    private static let whisperMargin = 0.1
    /// Two hearings time the same word at most this far apart.
    private static let sameWordSeconds = 0.4
    /// More words than this are not a whisper but another reading of the sentence.
    private static let whisperedWords = 4
    /// Three words were the most heard twice.
    private static let seamWords = 4

    private static func bare(_ word: some StringProtocol) -> String {
        word.lowercased().filter { $0.isLetter || $0.isNumber }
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
