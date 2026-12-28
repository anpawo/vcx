import Testing
@testable import LiveText

@Test(arguments: [
    ("si c'est des zoomés maximum", "si c'est dézoomé maximum"),
    ("si c'est désomé au maximum", "si c'est dézoomé au maximum"),
    ("Des zoomer la carte.", "Dézoomer la carte."),
    ("une session clash of clan, et clash of clans", "une session Clash of Clans, et Clash of Clans"),
    ("l'application TradeRépublique.", "l'application Trade Republic."),
    ("les binaires de cloud code, et l'application Cloud", "les binaires de Claude Code, et l'application Claude"),
    ("les sessions VSX, N Fusion et Stelle.", "les sessions VCX, Enfusion et Stele."),
    ("Queen 4 et Buy the Deep avec Marie Géant", "Qwen4 et Buy the dip avec Marie Jehan"),
    ("chaque H de V, en fonction de l'âge de V", "chaque HDV, en fonction de l'HDV"),
])
func `writes a misheard word as he says it`(heard: String, right: String) {
    #expect(Vocabulary.corrected(heard) == right)
}

@Test(arguments: ["des zones et des zooms", "je veux zoomer", "Google Cloud", "une cloche, des hommes, des sommes", "il est désormais prêt", "Open VSX", "les sessions cloud", "à l'âge de vingt ans", "la fusion"])
func `leaves other words alone`(text: String) {
    #expect(Vocabulary.corrected(text) == text)
}

@Test func `reads what is written before a word to correct it`() {
    #expect(Vocabulary.corrected(" cloud sur mon téléphone", after: "utilisé par l'application") == " Claude sur mon téléphone")
    #expect(Vocabulary.corrected(" et cloud", after: "l'application Cloud") == " et cloud")
}

@Test func `corrects the live text and the settled one`() async throws {
    var transcript = LiveTranscript()
    transcript.hear((0..<Stretch.sampleRate).map { $0 % 40 < 20 ? 0.3 : -0.3 })
    let heard = Hearing(text: "C'est des zoomés", confidence: 0.95)

    let live = try await transcript.pass { _ in heard }
    let settled = try await transcript.pass(last: true) { _ in heard }

    #expect(live == Change(settled: "", live: "C'est dézoomé"))
    #expect(settled == Change(settled: "C'est dézoomé", live: ""))
}
