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
        (#"cloud code"#, "Claude Code"),
        (#"(?<=l['’]application )cloud"#, "Claude"),
        (#"(?<!open )vsx"#, "VCX"),
        (#"n[ -]fusion"#, "Enfusion"),
        (#"stelle?"#, "Stele"),
        (#"queen ?4"#, "Qwen4"),
        (#"buy the deep"#, "buy the dip"),
        (#"marie géant"#, "Marie Jehan"),
        (#"h ?2 ?v|h de v|[âa]ge de v"#, "HDV"),
    ].map { pattern, right in
        (try! NSRegularExpression(pattern: #"(?<![\p{L}\p{N}])(?:"# + pattern + #")(?![\p{L}\p{N}])"#, options: .caseInsensitive), right)
    }

    /// `text` with its misheard words replaced; `context`, what is written before it, is read and left as it is.
    static func corrected(_ text: String, after context: String = "") -> String {
        misheard.reduce(text) { text, rule in
            let (wrong, right) = rule
            let whole = context + text
            let place = NSRange(whole.index(whole.startIndex, offsetBy: context.count)..., in: whole)
            var fixed = whole
            for match in wrong.matches(in: whole, options: .withTransparentBounds, range: place).reversed() {
                guard let range = Range(match.range, in: whole), let target = Range(match.range, in: fixed) else { continue }
                let capital = whole[range].first?.isUppercase ?? false
                fixed.replaceSubrange(target, with: capital ? right.prefix(1).uppercased() + right.dropFirst() : right)
            }
            return String(fixed.dropFirst(context.count))
        }
    }
}
