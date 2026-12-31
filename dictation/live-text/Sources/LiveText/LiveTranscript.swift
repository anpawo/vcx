/// What one pass changed: text that will not change again, then the text still being heard, which replaces the last one.
public struct Change: Sendable, Equatable {
    public let settled: String
    public let live: String

    public init(settled: String, live: String) { (self.settled, self.live) = (settled, live) }
}

/// Speech written as it is said: what is being said is heard again whole at each pass and its text corrected, what is
/// finished settles.
public struct LiveTranscript: Sendable {
    /// A pass that keeps less than this share of the words shown, with a lower confidence, slipped into the other
    /// language: measured on French recordings, a slip loses 0.05 to 0.2 of confidence.
    static let agreementNeeded = 0.6
    static let confidenceLost: Float = 0.04
    /// Fewer words shown say too little: the first passes over a sentence often change most of them.
    static let wordsToJudge = 8
    /// The last words of a pass may be cut off, or made up from half a word.
    static let unsureWords = 2
    /// Under this, a pass is in the wrong language: none of its words are kept.
    static let sureConfidence: Float = 0.8
    /// Silence put before a stretch to make the model decode it afresh.
    static let leadSeconds = 0.3
    /// Heard with this much silence after it, a last word is whole.
    static let restSeconds = 0.3
    /// Of a stretch that holds only silence, what is kept for the start of the next word.
    static let keptSilenceSeconds = 0.5

    public private(set) var stretch = Stretch()
    private var shown = Hearing(text: "", confidence: 0)
    private var written = ""
    /// Samples no pass has heard yet.
    private var unheard = 0
    /// Whether a pass has heard the silence after his last word.
    private var restHeard = false

    public init() {}

    public mutating func hear(_ samples: [Float]) {
        stretch.hear(samples)
        unheard += samples.count
    }

    /// Leaves out what was heard and not settled: he wrote those words himself.
    public mutating func forget() {
        stretch.cut(at: stretch.seconds)
        shown = Hearing(text: "", confidence: 0)
        (unheard, restHeard) = (0, false)
    }

    /// Hears the stretch once more. `last`: nothing follows, so all of it settles.
    public mutating func pass(last: Bool = false, listen: ([Float]) async throws -> Hearing) async throws -> Change {
        guard stretch.holdsSpeech else {
            stretch.cut(at: last ? stretch.seconds : stretch.seconds - Self.keptSilenceSeconds)
            return settle(last ? shown.text : "", keeping: last ? Hearing(text: "", confidence: 0) : shown)
        }
        // The model words the same speech otherwise as the silence after it grows: heard once with it, the text stays.
        if restHeard, !last, stretch.isQuiet(last: unheard) { return settle(cutting: shown) }
        (unheard, restHeard) = (0, stretch.isQuiet(last: Int(Self.restSeconds * Double(Stretch.sampleRate))))
        var settled = "", heard = try await surest(listen)
        if slipped(heard), let (sure, from) = sureStart() {
            settled += settle(sure, keeping: Hearing(text: "", confidence: 0)).settled
            stretch.cut(at: from)
            heard = try await listen(stretch.samples).dropping(repeated: written)
        }
        let whispers = stretch.whispers()
        if !whispers.isEmpty { heard = heard.adding(whispered: try await listen(stretch.raising(whispers)), in: whispers) }
        if shown.confidence >= Self.sureConfidence { heard = heard.keeping(startOf: shown) }
        guard !last else {
            stretch.cut(at: stretch.seconds)
            let rest = settle(heard.text, keeping: Hearing(text: "", confidence: 0))
            return Change(settled: settled + rest.settled, live: "")
        }
        let change = settle(cutting: heard)
        return Change(settled: settled + change.settled, live: change.live)
    }

    /// Settles what is finished in `heard`, a hearing of the whole stretch, and shows the rest.
    private mutating func settle(cutting heard: Hearing) -> Change {
        guard let cut = stretch.cut(after: heard) else { return settle("", keeping: heard) }
        stretch.cut(at: cut.seconds)
        let after = heard.tokens[cut.tokens...]
        // What is left is heard afresh, from its own start.
        restHeard = false
        return settle(after.isEmpty ? heard.text : Hearing.spell(heard.tokens[..<cut.tokens]), keeping: Hearing(text: Hearing.spell(after), confidence: heard.confidence))
    }

    /// The stretch as heard, or as heard behind a short silence when the first pass slipped and that one is surer.
    private func surest(_ listen: ([Float]) async throws -> Hearing) async throws -> Hearing {
        let first = try await listen(stretch.samples).dropping(repeated: written)
        guard slipped(first) else { return first }
        let lead = [Float](repeating: 0, count: Int(Self.leadSeconds * Double(Stretch.sampleRate)))
        let second = try await listen(lead + stretch.samples)
        guard second.confidence > first.confidence else { return first }
        return Hearing(text: second.text, confidence: second.confidence, tokens: second.tokens.map {
            .init($0.text, start: max(0, $0.start - Self.leadSeconds), end: max(0, $0.end - Self.leadSeconds))
        }).dropping(repeated: written)
    }

    private func slipped(_ heard: Hearing) -> Bool {
        shown.words.count >= Self.wordsToJudge && heard.confidence < shown.confidence - Self.confidenceLost && heard.agreement(with: shown) < Self.agreementNeeded
    }

    /// The text shown short of its last words, and where these start.
    private func sureStart() -> (String, Double)? {
        let words = shown.tokens.indices.filter { shown.tokens[$0].text.hasPrefix(" ") }
        guard let word = words.dropLast(Self.unsureWords - 1).last, word > 0 else { return nil }
        return (Hearing.spell(shown.tokens[..<word]), stretch.gap(before: shown.tokens[word].start))
    }

    /// Adds `text` to what is written, joined to it as one sentence or the next one.
    private mutating func settle(_ text: String, keeping live: Hearing) -> Change {
        let settled = joined(text)
        written += settled
        shown = live
        return Change(settled: settled, live: joined(live.text))
    }

    private func joined(_ text: String) -> String {
        guard !text.isEmpty else { return "" }
        guard !written.isEmpty else { return Vocabulary.corrected(text) }
        return Vocabulary.corrected(" " + (Stretch.closes(written) ? text : Self.continued(text)), after: written)
    }

    /// Each stretch starts with a capital: taken off in the middle of a sentence, except on "I" and acronyms.
    private static func continued(_ text: String) -> String {
        let word = text.prefix { $0.isLetter }
        return word == "I" || word.dropFirst().contains(where: \.isUppercase) ? text : text.prefix(1).lowercased() + text.dropFirst()
    }
}
