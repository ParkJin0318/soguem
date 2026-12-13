import Foundation
@preconcurrency import CoreAudio
import CoreGraphics
@preconcurrency import ScreenCaptureKit

public struct ConferencingApp: Sendable, Equatable {
    public let name: String
    public let titleHints: [String]

    public init(name: String, titleHints: [String]) {
        self.name = name
        self.titleHints = titleHints
    }
}

public struct ConferencingWindow: Sendable, Equatable {
    public let appName: String
    public let title: String

    public init(appName: String, title: String) {
        self.appName = appName
        self.title = title
    }
}

public protocol CallSignaling: Sendable {
    func conferencingAppOnMicrophone() async -> String?
    func conferencingWindow(bundleID: String) async -> ConferencingWindow?
}

public enum CallDetector {
    public static let conferencingApps: [String: ConferencingApp] = [
        "com.google.Chrome": ConferencingApp(name: "Google Chrome", titleHints: ["Meet", "미트"]),
        "com.apple.Safari": ConferencingApp(name: "Safari", titleHints: ["Meet", "미트"]),
        "com.tinyspeck.slackmacgap": ConferencingApp(name: "Slack", titleHints: ["Huddle", "허들"]),
        "us.zoom.xos": ConferencingApp(name: "Zoom", titleHints: ["Zoom Meeting", "Zoom 회의"]),
        "com.microsoft.teams2": ConferencingApp(name: "Microsoft Teams",
                                                titleHints: ["Meeting", "회의"]),
    ]

    public static func conferencingKey(forBundleID bundleID: String) -> String? {
        conferencingApps.keys.first { bundleID == $0 || bundleID.hasPrefix($0 + ".") }
    }
}

public struct SystemCallSignals: CallSignaling {
    private let selfBundleID: String
    static let soundingMark = "\u{1F50A}"

    public init(selfBundleID: String = Bundle.main.bundleIdentifier ?? "") {
        self.selfBundleID = selfBundleID
    }

    public func conferencingAppOnMicrophone() async -> String? {
        microphoneApp(among: Self.audioProcesses())
    }

    func microphoneApp(among processes: [AudioObjectID]) -> String? {
        for process in processes {
            guard Self.isRunningInput(process),
                  let bundleID = Self.bundleID(of: process), !isSelf(bundleID),
                  let key = CallDetector.conferencingKey(forBundleID: bundleID)
            else { continue }
            return key
        }
        return nil
    }

    public func conferencingWindow(bundleID: String) async -> ConferencingWindow? {
        guard CGPreflightScreenCaptureAccess() else { return nil }
        guard let content = try? await SCShareableContent
            .excludingDesktopWindows(true, onScreenWindowsOnly: true) else { return nil }
        var appName: String?
        var sounding: String?
        let hints = CallDetector.conferencingApps[bundleID]?.titleHints ?? []
        for window in content.windows {
            guard let app = window.owningApplication,
                  CallDetector.conferencingKey(forBundleID: app.bundleIdentifier) == bundleID
            else { continue }
            appName = app.applicationName
            guard let title = window.title, !title.isEmpty else { continue }
            let cleaned = Self.cleanTitle(title, appName: app.applicationName)
            if hints.contains(where: { title.localizedCaseInsensitiveContains($0) }) {
                return ConferencingWindow(appName: app.applicationName, title: cleaned)
            }
            if sounding == nil, title.contains(Self.soundingMark) { sounding = cleaned }
        }
        guard let appName else { return nil }
        return ConferencingWindow(appName: appName, title: sounding ?? "")
    }

    private func isSelf(_ bundleID: String) -> Bool {
        guard !selfBundleID.isEmpty else { return false }
        return bundleID == selfBundleID || bundleID.hasPrefix(selfBundleID + ".")
    }

    static func audioProcesses() -> [AudioObjectID] {
        var address = processListAddress
        var size: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(
            AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size) == noErr,
            size > 0 else { return [] }
        var ids = [AudioObjectID](repeating: AudioObjectID(kAudioObjectUnknown),
                                  count: Int(size) / MemoryLayout<AudioObjectID>.size)
        guard AudioObjectGetPropertyData(
            AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size, &ids) == noErr
        else { return [] }
        return ids
    }

    static let processListAddress = AudioObjectPropertyAddress(
        mSelector: kAudioHardwarePropertyProcessObjectList,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain)

    static let runningInputAddress = AudioObjectPropertyAddress(
        mSelector: kAudioProcessPropertyIsRunningInput,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain)

    private static func isRunningInput(_ process: AudioObjectID) -> Bool {
        var address = runningInputAddress
        var running: UInt32 = 0
        var size = UInt32(MemoryLayout<UInt32>.size)
        let status = AudioObjectGetPropertyData(process, &address, 0, nil, &size, &running)
        return status == noErr && running != 0
    }

    private static func bundleID(of process: AudioObjectID) -> String? {
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioProcessPropertyBundleID,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain)
        var value: CFString?
        var size = UInt32(MemoryLayout<CFString?>.size)
        let status = withUnsafeMutablePointer(to: &value) {
            AudioObjectGetPropertyData(process, &address, 0, nil, &size, $0)
        }
        guard status == noErr, let bundleID = value as String?, !bundleID.isEmpty else { return nil }
        return bundleID
    }

    static func cleanTitle(_ title: String, appName: String) -> String {
        var cleaned = Substring(title)
        if let tag = cleaned.range(of: " - \(appName)") { cleaned = cleaned[..<tag.lowerBound] }
        while let last = cleaned.last, titleMarks.contains(last) { cleaned.removeLast() }
        while let first = cleaned.first, titleMarks.contains(first) { cleaned.removeFirst() }
        return String(cleaned)
    }

    private static let titleMarks: Set<Character> = [" ", "*", "\u{1F50A}", "\u{1F3E0}"]
}

public final class MicrophoneUseWatcher: @unchecked Sendable {
    private let signals: SystemCallSignals
    private let onChange: @Sendable (String?) -> Void
    private let queue = DispatchQueue(label: "meeting.call-signals")
    private var listener: AudioObjectPropertyListenerBlock?
    private var watched: Set<AudioObjectID> = []
    private var reported = false
    private var last: String?

    public init(signals: SystemCallSignals, onChange: @escaping @Sendable (String?) -> Void) {
        self.signals = signals
        self.onChange = onChange
    }

    public func start() {
        queue.async { [self] in
            guard listener == nil else { return }
            let listener: AudioObjectPropertyListenerBlock = { [weak self] _, _ in self?.refresh() }
            var address = SystemCallSignals.processListAddress
            guard AudioObjectAddPropertyListenerBlock(
                AudioObjectID(kAudioObjectSystemObject), &address, queue, listener) == noErr else {
                FileHandle.standardError.write(Data("오디오 프로세스 목록을 지켜볼 수 없습니다\n".utf8))
                exit(1)
            }
            self.listener = listener
            refresh()
        }
    }

    public func stop() {
        queue.sync {
            guard let listener else { return }
            var address = SystemCallSignals.processListAddress
            AudioObjectRemovePropertyListenerBlock(
                AudioObjectID(kAudioObjectSystemObject), &address, queue, listener)
            address = SystemCallSignals.runningInputAddress
            for process in watched {
                AudioObjectRemovePropertyListenerBlock(process, &address, queue, listener)
            }
            watched = []
            self.listener = nil
        }
    }

    private func refresh() {
        guard let listener else { return }
        let processes = SystemCallSignals.audioProcesses()
        let current = Set(processes)
        var address = SystemCallSignals.runningInputAddress
        for process in watched.subtracting(current) {
            AudioObjectRemovePropertyListenerBlock(process, &address, queue, listener)
        }
        for process in current.subtracting(watched) {
            AudioObjectAddPropertyListenerBlock(process, &address, queue, listener)
        }
        watched = current
        let key = signals.microphoneApp(among: processes)
        guard !reported || key != last else { return }
        reported = true
        last = key
        onChange(key)
    }
}
