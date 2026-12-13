import CoreGraphics
import Foundation
import MeetingCore

func emit(_ object: [String: Any]) {
    guard let data = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
    else { return }
    FileHandle.standardOutput.write(data + Data([0x0A]))
}

func fail(_ message: String, code: Int32 = 2) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(code)
}

func option(_ name: String, in arguments: [String]) -> String? {
    guard let index = arguments.firstIndex(of: name), index + 1 < arguments.count else { return nil }
    return arguments[index + 1]
}

func record(_ arguments: [String]) {
    guard arguments.count >= 2 else { fail("usage: meeting-audio record <dir> <id>") }
    let recorder = SystemAudioMeetingRecorder(
        recordingsDirectory: URL(fileURLWithPath: arguments[0]), tapName: "meeting-audio",
        boostsInputVolume: !arguments.contains("--no-boost"))
    let meetingID = arguments[1]
    signal(SIGPIPE, SIG_IGN)
    recorder.onMicGaveUp = { emit(["event": "micGaveUp"]) }

    Task {
        do {
            try await recorder.start(meetingID: meetingID)
            emit(["event": "started"])
        } catch {
            emit(["event": "error", "message": "\(error)"])
            exit(1)
        }
        Task {
            for await level in recorder.micLevels() {
                emit(["event": "level", "value": Double(level),
                      "system": Double(recorder.systemLevel())])
            }
        }
        func finish(reason: String?) async -> Never {
            do {
                let audio = try await recorder.stop()
                var stopped: [String: Any] = ["event": "stopped",
                                              "micStartOffset": audio.micStartOffset]
                if let system = audio.systemAudioURL { stopped["system"] = system.path }
                if let mic = audio.micURL { stopped["mic"] = mic.path }
                if let reason { stopped["reason"] = reason }
                emit(stopped)
                exit(0)
            } catch {
                emit(["event": "error", "message": "\(error)"])
                exit(1)
            }
        }
        while let line = readLine() {
            switch line.trimmingCharacters(in: .whitespaces) {
            case "pause":
                recorder.setPaused(true)
                emit(["event": "paused"])
            case "resume":
                recorder.setPaused(false)
                emit(["event": "resumed"])
            case "retry-mic":
                recorder.retryMic()
            case "stop":
                await finish(reason: nil)
            default:
                break
            }
        }
        await finish(reason: "stdin-closed")
    }
    dispatchMain()
}

func mix(_ arguments: [String]) {
    let system = option("--system", in: arguments).map(URL.init(fileURLWithPath:))
    let mic = option("--mic", in: arguments).map(URL.init(fileURLWithPath:))
    let offset = option("--offset", in: arguments).flatMap(Double.init) ?? 0
    Task {
        do {
            let output = try await AVFoundationAudioMixer()
                .mixForTranscription(system: system, mic: mic, micStartOffset: offset)
            emit(output.map { ["output": $0.path] } ?? [:])
            exit(0)
        } catch {
            emit(["error": "\(error)"])
            exit(1)
        }
    }
    dispatchMain()
}

func probe(_ arguments: [String]) {
    guard let path = arguments.first else { fail("usage: meeting-audio probe <file>") }
    let url = URL(fileURLWithPath: path)
    Task {
        var result: [String: Any] = ["hasSpeech": await AudioProbe.hasSpeech(url: url)]
        if let duration = await AudioProbe.duration(url: url) { result["duration"] = duration }
        emit(result)
        exit(0)
    }
    dispatchMain()
}

func signals(_ arguments: [String]) {
    let source = SystemCallSignals(selfBundleID: option("--self", in: arguments) ?? "")
    if arguments.contains("--watch") { watchSignals(source) }
    Task {
        let key = await source.conferencingAppOnMicrophone()
        emit(key.map { ["micApp": $0] } ?? [:])
        exit(0)
    }
    dispatchMain()
}

func watchSignals(_ source: SystemCallSignals) -> Never {
    let watcher = MicrophoneUseWatcher(signals: source) { key in
        emit(key.map { ["micApp": $0] } ?? [:])
    }
    watcher.start()
    Thread.detachNewThread {
        while readLine() != nil {}
        exit(0)
    }
    withExtendedLifetime(watcher) { dispatchMain() }
}

func screenAccess(_ arguments: [String]) -> Never {
    if CGPreflightScreenCaptureAccess() { exit(0) }
    guard arguments.contains("--request") else { exit(1) }
    if CGRequestScreenCaptureAccess() { exit(0) }
    let settings = Process()
    settings.executableURL = URL(fileURLWithPath: "/usr/bin/open")
    settings.arguments = ["x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"]
    try? settings.run()
    fail("시스템 설정 > 개인정보 보호 및 보안 > 화면 및 시스템 오디오 기록에서 soguem 를 켜 주십시오.", code: 1)
}

func window(_ arguments: [String]) {
    guard let bundleID = arguments.first else { fail("usage: meeting-audio window <bundleID>") }
    Task {
        let found = await SystemCallSignals(selfBundleID: "").conferencingWindow(bundleID: bundleID)
        emit(found.map { ["appName": $0.appName, "title": $0.title] } ?? [:])
        exit(0)
    }
    dispatchMain()
}

let arguments = Array(CommandLine.arguments.dropFirst())
switch arguments.first {
case "record": record(Array(arguments.dropFirst()))
case "mix": mix(Array(arguments.dropFirst()))
case "probe": probe(Array(arguments.dropFirst()))
case "signals": signals(Array(arguments.dropFirst()))
case "window": window(Array(arguments.dropFirst()))
case "screen-access": screenAccess(Array(arguments.dropFirst()))
default:
    if let name = arguments.first, let run = addonCommand(name) {
        run(Array(arguments.dropFirst()))
    } else {
        fail("usage: meeting-audio <record|mix|probe|signals [--watch]|window|screen-access> …")
    }
}
