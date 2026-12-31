import Testing
@testable import LiveText

private let rate = Stretch.sampleRate

/// `seconds` of a loud tone, or of silence.
private func sound(_ seconds: Double, loud: Bool = true) -> [Float] {
    (0..<Int(seconds * Double(rate))).map { loud ? ($0 % 40 < 20 ? 0.3 : -0.3) : 0 }
}

/// A hearing whose words follow each other, `each` seconds apart.
private func hearing(_ text: String, _ confidence: Float = 0.95, each: Double = 0.5) -> Hearing {
    let words = text.split(separator: " ")
    let tokens = words.enumerated().map { Hearing.Token((" " + $1), start: Double($0) * each, end: Double($0 + 1) * each) }
    return Hearing(text: text, confidence: confidence, tokens: tokens)
}

@Test func `corrects the text being said and settles none of it`() async throws {
    var transcript = LiveTranscript()

    transcript.hear(sound(1))
    let first = try await transcript.pass { _ in hearing("Fais un coche") }
    transcript.hear(sound(1))
    let second = try await transcript.pass { _ in hearing("Fais un push sur la branche") }

    #expect(first == Change(settled: "", live: "Fais un coche"))
    #expect(second == Change(settled: "", live: "Fais un push sur la branche"))
}

@Test func `settles a finished sentence and hears again only what follows it`() async throws {
    var transcript = LiveTranscript()
    transcript.hear(sound(4.9) + sound(0.1, loud: false) + sound(5))

    let change = try await transcript.pass { _ in hearing("Il faut corriger ça vite. Ensuite tu lances le build", each: 1) }

    #expect(change == Change(settled: "Il faut corriger ça vite.", live: " Ensuite tu lances le build"))
    #expect(abs(transcript.stretch.seconds - 5.05) < 0.05)
}

@Test func `keeps an open sentence through a pause and settles it after a long one`() async throws {
    var transcript = LiveTranscript()
    transcript.hear(sound(4) + sound(1, loud: false))
    let paused = try await transcript.pass { _ in hearing("Est-ce que tu peux...") }

    transcript.hear(sound(1.2, loud: false))
    let left = try await transcript.pass { _ in hearing("Est-ce que tu peux...") }

    #expect(paused.settled == "")
    #expect(left == Change(settled: "Est-ce que tu peux...", live: ""))
}

@Test func `refuses a pass that slips into English and keeps the French shown`() async throws {
    var transcript = LiveTranscript()
    transcript.hear(sound(4))
    _ = try await transcript.pass { _ in hearing("il faut modifier le texte en direct pour enlever", 0.97) }
    transcript.hear(sound(1))

    var passes = 0
    let change = try await transcript.pass { _ in
        passes += 1
        return passes < 3 ? hearing("modify the text live to take out the mother", 0.8) : hearing("Pour enlever les mots")
    }

    #expect(change == Change(settled: "il faut modifier le texte en direct", live: " pour enlever les mots"))
}

@Test func `takes the surer of two passes when the first one slips`() async throws {
    var transcript = LiveTranscript()
    transcript.hear(sound(4))
    _ = try await transcript.pass { _ in hearing("il me fait toujours les mêmes exemples de test", 0.95) }

    var passes = 0
    let change = try await transcript.pass { _ in
        passes += 1
        return passes == 1 ? hearing("he always does the same", 0.78) : hearing("il me fait toujours les mêmes exemples de test et là", 0.96)
    }

    #expect(change == Change(settled: "", live: "il me fait toujours les mêmes exemples de test et là"))
}

@Test func `cuts a sentence that never ends and joins both halves in lower case`() async throws {
    var transcript = LiveTranscript()
    let words = Array(repeating: "mot", count: 26).joined(separator: " ")
    transcript.hear(sound(6) + sound(0.5, loud: false) + sound(6.5))

    let cut = try await transcript.pass { _ in hearing(words) }
    let end = try await transcript.pass(last: true) { _ in hearing("Et la suite.") }

    #expect(cut.settled.split(separator: " ").count == 13)
    #expect(end == Change(settled: " et la suite.", live: ""))
}

@Test func `writes nothing for silence and never asks the model about it`() async throws {
    var transcript = LiveTranscript()
    transcript.hear(sound(5, loud: false))

    let change = try await transcript.pass { _ in
        Issue.record("heard silence")
        return hearing("Merci.")
    }

    #expect(change == Change(settled: "", live: ""))
    #expect(transcript.stretch.seconds == LiveTranscript.keptSilenceSeconds)
}

@Test func `takes a short text heard otherwise without cutting it`() async throws {
    var transcript = LiveTranscript()
    transcript.hear(sound(1))
    _ = try await transcript.pass { _ in hearing("Je te donne un nom", 0.98) }

    let change = try await transcript.pass { _ in hearing("Il était changé", 0.8) }

    #expect(change == Change(settled: "", live: "Il était changé"))
}

@Test func `writes once the words a cut leaves at the start of what follows`() async throws {
    var transcript = LiveTranscript()
    let words = Array(repeating: "mot", count: 22).joined(separator: " ")
    transcript.hear(sound(6) + sound(0.5, loud: false) + sound(6.5))

    let cut = try await transcript.pass { _ in hearing(words + " dis-moi combien il y") }
    let kept = cut.settled.split(separator: " ").suffix(2).joined(separator: " ")
    let end = try await transcript.pass(last: true) { _ in hearing(kept.capitalized + " a de questions.", each: 0.1) }

    #expect(end.settled == " a de questions.")
}

@Test func `keeps a word said twice when it comes after the start`() {
    let heard = Hearing(text: "très bien", confidence: 1, tokens: [.init(" très", start: 0.4, end: 0.6), .init(" bien", start: 0.6, end: 0.9)])

    #expect(heard.dropping(repeated: "c'est très") == heard)
    #expect(heard.dropping(repeated: "") == heard)
}

@Test func `keeps the words heard before a later pass starts`() async throws {
    var transcript = LiveTranscript()
    transcript.hear(sound(2))
    _ = try await transcript.pass { _ in hearing("pour répondre. Tu peux") }
    let late = Hearing(text: "Tu peux insérer", confidence: 0.96, tokens: [.init(" Tu", start: 1.5, end: 1.7), .init(" peux", start: 1.7, end: 2), .init(" insérer", start: 2, end: 2.4)])

    let change = try await transcript.pass { _ in late }

    #expect(change.live == "pour répondre. Tu peux insérer")
}

private let whispered = sound(1) + sound(0.5).map { $0 / 100 } + sound(1)

/// What the model hears of `whispered`: `raised` once its whisper is made louder.
private func hearing(_ plain: Hearing, raised: Hearing) -> ([Float]) -> Hearing {
    { $0 == whispered ? plain : raised }
}

private let skipped = Hearing(text: "répondre. Tu peux", confidence: 0.96, tokens: [.init(" répondre.", start: 0, end: 1), .init(" Tu", start: 1.35, end: 1.6), .init(" peux", start: 1.6, end: 2)])

@Test func `adds the words whispered between two loud ones`() async throws {
    var transcript = LiveTranscript()
    transcript.hear(whispered)
    let raised = Hearing(text: "", confidence: 0.9, tokens: [
        .init(" répondre.", start: 0, end: 1), .init(" Est", start: 1.05, end: 1.1), .init("-ce", start: 1.1, end: 1.2),
        .init(" que", start: 1.2, end: 1.4), .init(" tu", start: 1.5, end: 1.6), .init(" pourrais", start: 1.6, end: 2),
    ])

    let change = try await transcript.pass(listen: hearing(skipped, raised: raised))

    #expect(change.live == "répondre. Est-ce que tu peux")
}

@Test func `ignores another reading of the words around a whisper`() async throws {
    var transcript = LiveTranscript()
    transcript.hear(whispered)
    let raised = Hearing(text: "", confidence: 0.99, tokens: [.init(" respond.", start: 0, end: 1), .init(" Can", start: 1.1, end: 1.3), .init(" tu", start: 1.5, end: 1.6)])

    let change = try await transcript.pass(listen: hearing(skipped, raised: raised))

    #expect(change.live == "répondre. Tu peux")
}

@Test func `leaves the text as it is while he says nothing more, and hears again once he does`() async throws {
    var transcript = LiveTranscript(), passes = 0
    transcript.hear(sound(2))
    _ = try await transcript.pass { _ in hearing("Est-ce que tu me") }
    var shown: [String] = []

    for _ in 0..<3 {
        transcript.hear(sound(0.5, loud: false))
        shown.append(try await transcript.pass { _ in
            passes += 1
            return hearing(passes == 1 ? "Est-ce que tu me reçois ?" : "Est-ce que tu reçois ?")
        }.live)
    }
    transcript.hear(sound(0.5))
    let spoken = try await transcript.pass { _ in hearing("Est-ce que tu me reçois bien ?") }

    #expect(passes == 1)
    #expect(shown == Array(repeating: "Est-ce que tu me reçois ?", count: 3))
    #expect(spoken.live == "Est-ce que tu me reçois bien ?")
}

@Test func `settles what is shown after a long silence without hearing it again`() async throws {
    var transcript = LiveTranscript()
    transcript.hear(sound(3) + sound(1, loud: false))
    _ = try await transcript.pass { _ in hearing("Lance le build") }

    transcript.hear(sound(1.2, loud: false))
    let left = try await transcript.pass { _ in Issue.record("heard again"); return hearing("Lance le bug") }

    #expect(left == Change(settled: "Lance le build", live: ""))
}

@Test func `leaves the text as it is over a noisy room's silence`() async throws {
    // Measured: a room at 0.15 of the voice, above the 0.12 a silence stays under in a quiet one.
    let room = { (seconds: Double) in sound(seconds).map { $0 * 0.15 } }
    var transcript = LiveTranscript()
    transcript.hear(sound(3) + room(0.5))
    _ = try await transcript.pass { _ in hearing("Et le visage de") }

    transcript.hear(room(0.5))
    let left = try await transcript.pass { _ in Issue.record("heard again"); return hearing("Et le visage 2.") }

    #expect(left.live == "Et le visage de")
}
