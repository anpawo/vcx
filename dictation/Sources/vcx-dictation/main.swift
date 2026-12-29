// Live dictation for VCX: started when he speaks, ended by the line "stop" on standard input, or its end;
// the line "cut" forgets what was heard and not settled.
// It writes one JSON object a line: {"state": "loading", "progress": 0.4}, {"state": "listening"},
// {"settled": "...", "live": "..."} after each pass, {"state": "done"}, {"error": "..."}.
// `vcx-dictation <file.wav>` hears that file (16 kHz, mono) in place of the microphone.
// `vcx-dictation --text <file.wav>` hears that file as fast as the model goes and writes only {"text": "..."}: Jarvis,
// on his phone, sends what he said as a recording.
// `vcx-dictation --stream` hears standard input (16 kHz, mono, 16-bit samples, no header) in place of the microphone, until
// its end: Jarvis again, while he is still speaking.
// `vcx-dictation --prepare` only gets the model ready: its download, then the minute macOS takes to compile it for each
// new build of this program.

import Foundation
import LiveText
import Synchronization

/// New speech needed before the stretch is heard again.
let passSeconds = 0.5
let pollInterval = Duration.milliseconds(50)
/// How much more of a recording each pass hears: longer than live, as nobody watches it being written.
let recordingStepSeconds = 1.0
/// A microphone left on: nothing said for this long ends the dictation.
let silenceLimit = Duration.seconds(60)

let output = Mutex(FileHandle.standardOutput)

func say(_ fields: [String: Any]) {
    guard let data = try? JSONSerialization.data(withJSONObject: fields) else { return }
    output.withLock { $0.write(data + Data("\n".utf8)) }
}

func loadRecognizer() async throws -> Recognizer {
    try await Recognizer { say(["state": "loading", "progress": $0]) }
}

final class Orders: Sendable {
    private let stopped = Atomic(false), cut = Atomic(false)
    var ending: Bool { stopped.load(ordering: .acquiring) }
    func stop() { stopped.store(true, ordering: .releasing) }
    func forget() { cut.store(true, ordering: .releasing) }
    func takeCut() -> Bool { cut.exchange(false, ordering: .acquiringAndReleasing) }
}

/// Hears what arrives until told to stop, then the rest once.
func transcribe(_ inbox: Inbox, with recognizer: Recognizer, following orders: Orders) async throws {
    var transcript = LiveTranscript(), waiting = 0, shown = Change(settled: "", live: ""), spoke = ContinuousClock.now
    while true {
        let over = orders.ending
        let samples = inbox.take()
        transcript.hear(samples)
        if orders.takeCut() {
            transcript.forget()
            shown = Change(settled: "", live: "")
        }
        waiting += samples.count
        if over || Double(waiting) >= passSeconds * Double(Stretch.sampleRate) {
            waiting = 0
            let change = try await transcript.pass(last: over) { try await recognizer.hear($0) }
            if change != Change(settled: "", live: shown.live) {
                say(["settled": change.settled, "live": change.live])
                spoke = .now
            }
            shown = change
        }
        if over { return }
        if .now - spoke > silenceLimit { orders.stop() }
        try await Task.sleep(for: pollInterval)
    }
}

func write(_ path: String) async throws {
    let recording = try Recording(path), recognizer = try await Recognizer { _ in }
    let step = Int(recordingStepSeconds * Double(Stretch.sampleRate))
    var transcript = LiveTranscript(), text = "", heard = 0
    repeat {
        let next = min(heard + step, recording.samples.count)
        transcript.hear(Array(recording.samples[heard..<next]))
        heard = next
        text += try await transcript.pass(last: heard == recording.samples.count) { try await recognizer.hear($0) }.settled
    } while heard < recording.samples.count
    say(["text": text.trimmingCharacters(in: .whitespaces)])
}

/// Hears standard input as it comes, and stops at its end.
func stream() async throws {
    let inbox = Inbox(), orders = Orders()
    Thread.detachNewThread {
        var rest = Data()
        while case let data = FileHandle.standardInput.availableData, !data.isEmpty {
            rest += data
            let whole = rest.count / 2 * 2
            inbox.put(rest.prefix(whole).withUnsafeBytes { bytes in
                bytes.bindMemory(to: Int16.self).map { Float(Int16(littleEndian: $0)) / 32768 }
            })
            rest = Data(rest.dropFirst(whole))
        }
        orders.stop()
    }
    try await transcribe(inbox, with: loadRecognizer(), following: orders)
    say(["state": "done"])
}

func run() async throws {
    let inbox = Inbox(), orders = Orders(), microphone = Microphone()
    Thread.detachNewThread {
        while let line = readLine(), line != "stop" {
            if line == "cut" { orders.forget() }
        }
        orders.stop()
    }
    // The microphone opens first: what is said while the model loads is heard too.
    if let path = CommandLine.arguments.dropFirst().first {
        let recording = try Recording(path)
        Task {
            await recording.play(into: inbox)
            orders.stop()
        }
    } else {
        try await microphone.start(into: inbox)
    }
    say(["state": "listening"])
    let recognizer = try await loadRecognizer()
    say(["state": "listening"])
    // The microphone closes as soon as he stops, before the last pass.
    let closing = Task {
        while !orders.ending { try await Task.sleep(for: pollInterval) }
        microphone.stop()
    }
    try await transcribe(inbox, with: recognizer, following: orders)
    try await closing.value
    say(["state": "done"])
}

do {
    let arguments = CommandLine.arguments.dropFirst()
    switch arguments.first {
    case "--prepare": _ = try await loadRecognizer()
    case "--text" where arguments.count == 2: try await write(arguments.last!)
    case "--stream": try await stream()
    default: try await run()
    }
} catch {
    say(["error": "\(error)"])
    exit(1)
}
