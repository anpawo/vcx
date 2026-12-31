/// The audio still being heard again at each pass, and where it may be cut. What is before a cut is settled: its text
/// never changes again, so a bad pass over what follows cannot rewrite it.
public struct Stretch: Sendable {
    public static let sampleRate = 16_000
    /// A finished sentence settles once this much speech follows it: its last words no longer change.
    static let secondsAfterSentence = 1.5
    /// A silence that settles whatever was said. Shorter, it can be a hesitation: cut there, the model ends the sentence.
    static let pauseSeconds = 2.0
    /// The model turns French into English when a stretch runs long: it is cut at its quietest point from here on.
    static let longestSeconds = 12.0
    /// The model hears a sentence better with the one before it: a stretch is cut between two sentences from here on, and
    /// at a pause from half of it.
    static let sentenceSeconds = 8.0
    static let shortestSeconds = 4.0
    static let earliestShare = 0.4
    /// "M." is a title, or an "um" misheard, not the end of a sentence.
    static let shortestWord = 2
    /// The cut leaves the audio around a word whole.
    static let marginSeconds = 0.08
    static let blockSeconds = 0.02
    /// Quieter than this share of the stretch's loud parts, a block is a silence.
    static let silenceShare: Float = 0.12
    /// Room noise alone, whatever the stretch's own level.
    static let silenceFloor: Float = 0.0015
    /// In a noisy room, a silence stays under this many times the stretch's quietest parts, themselves under this share
    /// of its loud parts: with no pause in it, the quietest parts are speech.
    static let roomNoiseGain: Float = 2
    static let loudestNoiseShare: Float = 0.25
    /// A whispered "est-ce que" was at 0.01 of the loud parts, 0.15 s of it above room noise within 0.5 s.
    static let whisperShare: Float = 0.03
    static let whisperSeconds = 0.25
    static let voicedSeconds = 0.1
    static let whisperGain: Float = 16

    public private(set) var samples: [Float] = []

    public init() {}

    public var seconds: Double { Double(samples.count) / Double(Self.sampleRate) }

    public mutating func hear(_ more: [Float]) { samples += more }

    /// Drops everything up to `seconds`.
    public mutating func cut(at seconds: Double) {
        samples.removeFirst(min(samples.count, max(0, Int(seconds * Double(Self.sampleRate)))))
    }

    /// Whether any part is louder than room noise.
    public var holdsSpeech: Bool { levels().contains { $0 > Self.silenceFloor * 4 } }

    /// Whether he says nothing in the last `count` samples.
    func isQuiet(last count: Int) -> Bool {
        let levels = levels()
        let noise = min(Self.loudness(of: levels) * Self.loudestNoiseShare, Self.quietness(of: levels) * Self.roomNoiseGain)
        let threshold = max(Self.silence(in: levels), noise)
        let blocks = Int((Double(count) / Double(Self.sampleRate) / Self.blockSeconds).rounded(.up))
        return Double(levels.suffix(blocks).count { $0 >= threshold }) * Self.blockSeconds < Self.voicedSeconds
    }

    /// Where the audio is cut, and how many of the hearing's tokens come before.
    struct Cut: Equatable {
        let seconds: Double
        let tokens: Int
    }

    /// Where to cut now that `hearing` was heard over the whole stretch, or nil to keep listening to all of it.
    func cut(after hearing: Hearing) -> Cut? {
        let levels = levels(), silences = Self.silences(in: levels)
        if let last = silences.last, last.upperBound >= seconds - Self.blockSeconds * 2, seconds >= Self.shortestSeconds {
            if last.upperBound - last.lowerBound >= Self.pauseSeconds { return Cut(seconds: seconds, tokens: hearing.tokens.count) }
        }
        let sentences = hearing.tokens.indices.dropLast().filter { Self.endsSentence(hearing.tokens, at: $0) }
        for at in sentences.reversed() where seconds >= Self.sentenceSeconds {
            let next = hearing.tokens[at + 1].start
            guard next >= Self.shortestSeconds, seconds - next >= Self.secondsAfterSentence else { continue }
            if let quiet = Self.quietest(levels, from: hearing.tokens[at].start, to: next) { return Cut(seconds: quiet, tokens: at + 1) }
        }
        guard seconds >= Self.longestSeconds else { return nil }
        // Between two words of the second half: where the longest silence stands, else the last one before the end.
        let words = hearing.tokens.indices.filter {
            hearing.tokens[$0].text.hasPrefix(" ") && hearing.tokens[$0].start >= seconds * Self.earliestShare && seconds - hearing.tokens[$0].start >= Self.secondsAfterSentence
        }
        let silence = { (word: Int) in
            silences.first { $0.contains(hearing.tokens[word].start - Self.marginSeconds) }.map { $0.upperBound - $0.lowerBound } ?? 0
        }
        guard let word = words.max(by: { silence($0) <= silence($1) }) else { return nil }
        return Cut(seconds: gap(before: hearing.tokens[word].start), tokens: word)
    }

    /// Whether `text` ends a sentence; "..." is one still open.
    static func closes(_ text: String) -> Bool {
        text.last.map { ".?!".contains($0) } ?? false && !text.hasSuffix("..")
    }

    private static func endsSentence(_ tokens: [Hearing.Token], at index: Int) -> Bool {
        // A number's point has no blank after it.
        let text = tokens[...index].suffix(shortestWord + 2).map(\.text).joined()
        let word = text.split(separator: " ").last?.filter(\.isLetter) ?? ""
        return tokens[index + 1].text.hasPrefix(" ") && closes(text) && word.count >= shortestWord
    }

    /// The quietest point just before `time`, for a cut that keeps the word starting there.
    func gap(before time: Double) -> Double {
        Self.quietest(levels(), from: max(0, time - Self.marginSeconds * 3), to: time) ?? time
    }

    /// Where something is said far lower than the rest: a few words whispered before a loud one.
    func whispers() -> [Range<Double>] {
        let levels = levels(), quiet = Self.loudness(of: levels) * Self.whisperShare
        var found: [Range<Double>] = [], start = 0
        for (at, level) in levels.enumerated() where level >= quiet {
            let run = levels[start..<at], voiced = run.count { $0 > Self.silenceFloor }
            if Double(run.count) * Self.blockSeconds >= Self.whisperSeconds, Double(voiced) * Self.blockSeconds >= Self.voicedSeconds {
                found.append(Double(start) * Self.blockSeconds..<Double(at) * Self.blockSeconds)
            }
            start = at + 1
        }
        return found
    }

    /// The samples with `whispers` raised to where the model hears them.
    func raising(_ whispers: [Range<Double>]) -> [Float] {
        var raised = samples
        for whisper in whispers {
            for at in Int(whisper.lowerBound * Double(Self.sampleRate))..<min(samples.count, Int(whisper.upperBound * Double(Self.sampleRate))) {
                raised[at] = max(-1, min(1, samples[at] * Self.whisperGain))
            }
        }
        return raised
    }

    private static func loudness(of levels: [Float]) -> Float { levels.sorted()[safe: Int(Double(levels.count) * 0.9)] ?? 0 }

    private static func quietness(of levels: [Float]) -> Float { levels.sorted()[safe: levels.count / 10] ?? 0 }

    private func levels() -> [Float] {
        let size = Int(Self.blockSeconds * Double(Self.sampleRate))
        return stride(from: 0, to: samples.count, by: size).map { start in
            let block = samples[start..<min(start + size, samples.count)]
            return (block.reduce(0) { $0 + $1 * $1 } / Float(block.count)).squareRoot()
        }
    }

    private static func silence(in levels: [Float]) -> Float { max(silenceFloor, loudness(of: levels) * silenceShare) }

    private static func silences(in levels: [Float]) -> [Range<Double>] {
        let threshold = silence(in: levels)
        var found: [Range<Double>] = [], start: Int?
        for (at, level) in (levels + [.infinity]).enumerated() {
            if level < threshold {
                start = start ?? at
            } else if let begun = start {
                found.append(Double(begun) * blockSeconds..<Double(at) * blockSeconds)
                start = nil
            }
        }
        return found
    }

    private static func quietest(_ levels: [Float], from: Double, to: Double) -> Double? {
        let (first, last) = (max(0, Int((from + marginSeconds) / blockSeconds)), min(levels.count, Int((to + marginSeconds) / blockSeconds)))
        guard first < last else { return nil }
        // Over three blocks, so a dip inside a consonant does not win.
        let smooth = (first..<last).map { at in levels[max(0, at - 1)...min(levels.count - 1, at + 1)].reduce(0, +) }
        let quiet = smooth.indices.min { smooth[$0] < smooth[$1] }!
        return (Double(first + quiet) + 0.5) * blockSeconds
    }
}

extension Array {
    subscript(safe index: Int) -> Element? { indices.contains(index) ? self[index] : nil }
}
