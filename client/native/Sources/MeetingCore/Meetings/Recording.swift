import Foundation

public struct RecordedAudio: Sendable {
    public let systemAudioURL: URL?
    public let micURL: URL?
    public let micStartOffset: TimeInterval

    public init(systemAudioURL: URL?, micURL: URL?, micStartOffset: TimeInterval = 0) {
        self.systemAudioURL = systemAudioURL
        self.micURL = micURL
        self.micStartOffset = max(0, micStartOffset)
    }
}

public protocol MeetingRecording: Sendable {
    func start(meetingID: String) async throws
    func stop() async throws -> RecordedAudio
    func micLevels() -> AsyncStream<Float>
    func setPaused(_ paused: Bool)
}
