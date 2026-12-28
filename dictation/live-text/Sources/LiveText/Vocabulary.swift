import Foundation

/// The words he says often and the model misspells.
public enum Vocabulary {
    /// Favoured while the model listens: enough for "Claude" and "Trade Republic", which it wrote "Cloud" and
    /// "TradeRépublique".
    public static let favoured = [
        "dézoomé", "dézoomer", "zoomer", "VCX", "Claude", "Codex", "Trade Republic", "Clash of Clans", "commit", "push",
        "worktree", "prompt", "build", "token", "screenshot",
    ]

    /// What the model still writes wrong, as a whole-word pattern in any case. Only spellings that mean nothing else.
    private static let misheard = [
        (#"d[eé]s? ?zoomée?s?|désomm?ée?s?"#, "dézoomé"),
        (#"d[eé]s? ?zoomer"#, "dézoomer"),
        (#"clash of clans?"#, "Clash of Clans"),
        // A stretch that continues a sentence loses its first capital.
        (#"claude"#, "Claude"),
        (#"trade ?r[eé]publi(?:c|que)"#, "Trade Republic"),
    ].map { pattern, right in
        (try! NSRegularExpression(pattern: #"(?<![\p{L}\p{N}])(?:"# + pattern + #")(?![\p{L}\p{N}])"#, options: .caseInsensitive), right)
    }

    static func corrected(_ text: String) -> String {
        misheard.reduce(text) { text, rule in
            let (wrong, right) = rule
            var fixed = text
            for match in wrong.matches(in: text, range: NSRange(text.startIndex..., in: text)).reversed() {
                guard let range = Range(match.range, in: text), let place = Range(match.range, in: fixed) else { continue }
                let capital = text[range].first?.isUppercase ?? false
                fixed.replaceSubrange(place, with: capital ? right.prefix(1).uppercased() + right.dropFirst() : right)
            }
            return fixed
        }
    }
}
