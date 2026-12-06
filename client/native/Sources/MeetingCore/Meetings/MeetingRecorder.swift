import Foundation
@preconcurrency import AVFoundation
@preconcurrency import CoreAudio

private final class OneShotInput: @unchecked Sendable {
    private var buffer: AVAudioPCMBuffer?

    init(_ buffer: AVAudioPCMBuffer) { self.buffer = buffer }

    func next(_ status: UnsafeMutablePointer<AVAudioConverterInputStatus>) -> AVAudioBuffer? {
        guard let buffer else {
            status.pointee = .noDataNow
            return nil
        }
        self.buffer = nil
        status.pointee = .haveData
        return buffer
    }
}

final class MicTapState: @unchecked Sendable {
    private let lock = NSLock()
    private var file: AVAudioFile?
    private var converter: AVAudioConverter?
    private var levels: AsyncStream<Float>.Continuation?
    private var paused = false
    private var lastEndSeconds: Double?
    private static let gapTolerance = 0.05
    private(set) var droppedAfterClose = 0
    private var _firstBufferAt: Date?
    var firstBufferAt: Date? { lock.withLock { _firstBufferAt } }

    init() {}

    func open(file: AVAudioFile?) {
        lock.withLock { self.file = file }
    }

    func subscribe(_ continuation: AsyncStream<Float>.Continuation?) {
        let previous: AsyncStream<Float>.Continuation? = lock.withLock {
            let previous = levels
            levels = continuation
            return previous
        }
        previous?.finish()
    }

    func setPaused(_ paused: Bool) {
        lock.withLock {
            self.paused = paused
            lastEndSeconds = nil
        }
    }

    @discardableResult
    func receive(_ buffer: AVAudioPCMBuffer?, at time: AVAudioTime? = nil,
                 level: @Sendable () -> Float) -> Bool {
        lock.withLock {
            guard file != nil || levels != nil else {
                droppedAfterClose += 1
                return false
            }
            if paused {
                lastEndSeconds = nil
                levels?.yield(0)
                return false
            }
            if _firstBufferAt == nil, buffer != nil { _firstBufferAt = Date() }
            if let buffer, let file { write(buffer, at: time, to: file) }
            levels?.yield(level())
            return true
        }
    }

    private func fillGap(before time: AVAudioTime?, buffer: AVAudioPCMBuffer, in file: AVAudioFile) {
        guard let time, time.isHostTimeValid else { return }
        let start = AVAudioTime.seconds(forHostTime: time.hostTime)
        defer { lastEndSeconds = start + Double(buffer.frameLength) / buffer.format.sampleRate }
        guard let lastEnd = lastEndSeconds else { return }
        let gap = start - lastEnd
        guard gap > Self.gapTolerance else { return }
        let target = file.processingFormat
        var remaining = AVAudioFrameCount(gap * target.sampleRate)
        let chunk = AVAudioFrameCount(target.sampleRate)
        while remaining > 0 {
            let count = min(remaining, chunk)
            guard let silence = AVAudioPCMBuffer(pcmFormat: target, frameCapacity: count) else { return }
            silence.frameLength = count
            let audioBuffers = UnsafeMutableAudioBufferListPointer(silence.mutableAudioBufferList)
            for audioBuffer in audioBuffers where audioBuffer.mData != nil {
                memset(audioBuffer.mData, 0, Int(audioBuffer.mDataByteSize))
            }
            try? file.write(from: silence)
            remaining -= count
        }
    }

    private func write(_ buffer: AVAudioPCMBuffer, at time: AVAudioTime?, to file: AVAudioFile) {
        fillGap(before: time, buffer: buffer, in: file)
        let target = file.processingFormat
        guard buffer.format != target else {
            converter = nil
            try? file.write(from: buffer)
            return
        }
        if converter?.inputFormat != buffer.format {
            converter = AVAudioConverter(from: buffer.format, to: target)
        }
        let ratio = target.sampleRate / buffer.format.sampleRate
        guard let converter,
              let output = AVAudioPCMBuffer(
                pcmFormat: target,
                frameCapacity: AVAudioFrameCount((Double(buffer.frameLength) * ratio).rounded(.up)) + 1)
        else { return }
        let input = OneShotInput(buffer)
        converter.convert(to: output, error: nil) { _, status in input.next(status) }
        if output.frameLength > 0 { try? file.write(from: output) }
    }

    func close() {
        let previous: AsyncStream<Float>.Continuation? = lock.withLock {
            file = nil
            converter = nil
            lastEndSeconds = nil
            paused = false
            let previous = levels
            levels = nil
            return previous
        }
        previous?.finish()
    }
}

public final class SystemAudioMeetingRecorder: MeetingRecording, @unchecked Sendable {

    private let recordingsDirectory: URL
    private let micTap = MicTapState()
    private let systemTap: SystemAudioTap
    private let boostsInputVolume: Bool
    private var restoreInputVolume: Float?
    private let micQueue = DispatchQueue(label: "meeting.mic-engine")
    private let listenerQueue = DispatchQueue(label: "meeting.default-input")
    private var stopped = false
    private var restartGeneration = 0
    private var micEngine: AVAudioEngine?
    private var configurationObserver: NSObjectProtocol?
    private var defaultInputListener: AudioObjectPropertyListenerBlock?
    public var onMicGaveUp: (@Sendable () -> Void)?
    private var currentSystemURL: URL?
    private var currentMicURL: URL?

    public init(recordingsDirectory: URL, tapName: String, boostsInputVolume: Bool = true) {
        self.recordingsDirectory = recordingsDirectory
        self.boostsInputVolume = boostsInputVolume
        self.systemTap = SystemAudioTap(name: tapName)
    }

    public func start(meetingID: String) async throws {
        try FileManager.default.createDirectory(at: recordingsDirectory,
                                                withIntermediateDirectories: true)
        currentSystemURL = try systemTap.start(name: "\(meetingID)-system",
                                               in: recordingsDirectory)
        restoreInputVolume = boostsInputVolume ? InputDeviceVolume.raise() : nil
        do {
            let engine = AVAudioEngine()
            let format = engine.inputNode.outputFormat(forBus: 0)
            let (micURL, micFile) = try Self.openMicFile(directory: recordingsDirectory,
                                                         meetingID: meetingID, format: format)
            micTap.open(file: micFile)
            try micQueue.sync {
                stopped = false
                try startMicEngine(engine)
                installDefaultInputListener()
            }
            self.currentMicURL = micURL
        } catch {
            systemTap.stop()
            micTap.close()
            restoreInputVolumeIfNeeded()
            currentSystemURL = nil
            throw error
        }
    }

    private func startMicEngine(_ engine: AVAudioEngine) throws {
        let input = engine.inputNode
        let micTap = self.micTap
        input.installTap(onBus: 0, bufferSize: 4096, format: input.outputFormat(forBus: 0)) { buffer, when in
            micTap.receive(buffer, at: when, level: {
                SystemAudioMeetingRecorder.meterLevel(of: buffer)
            })
        }
        do {
            try engine.start()
        } catch {
            input.removeTap(onBus: 0)
            throw error
        }
        micEngine = engine
        let identity = ObjectIdentifier(engine)
        configurationObserver = NotificationCenter.default.addObserver(
            forName: .AVAudioEngineConfigurationChange, object: engine, queue: nil
        ) { [weak self] _ in
            guard let self else { return }
            self.micQueue.async { self.restartMicEngine(stalled: identity) }
        }
    }

    private func restartMicEngine(stalled: ObjectIdentifier) {
        guard !stopped, let current = micEngine, ObjectIdentifier(current) == stalled else { return }
        detachMicEngine()
        restartGeneration += 1
        startReplacementEngine(generation: restartGeneration, attempt: 0)
    }

    private func startReplacementEngine(generation: Int, attempt: Int) {
        guard !stopped, generation == restartGeneration else { return }
        let next = AVAudioEngine()
        var failure: Error?
        if next.inputNode.outputFormat(forBus: 0).sampleRate > 0 {
            do {
                try startMicEngine(next)
                return
            } catch {
                failure = error
            }
        }
        guard attempt + 1 < Self.restartAttempts else {
            let reason = failure.map { "\($0)" } ?? "입력 형식을 얻지 못했습니다"
            FileHandle.standardError.write(Data("마이크 엔진을 다시 켜지 못해 마이크 녹음을 포기합니다: \(reason)\n".utf8))
            onMicGaveUp?()
            return
        }
        micQueue.asyncAfter(deadline: .now() + Self.restartInterval) { [self] in
            startReplacementEngine(generation: generation, attempt: attempt + 1)
        }
    }

    private static let restartAttempts = 5
    private static let restartInterval: TimeInterval = 3

    public func retryMic() {
        micQueue.async { [self] in
            guard !stopped else { return }
            if micEngine != nil { detachMicEngine() }
            restartGeneration += 1
            startReplacementEngine(generation: restartGeneration, attempt: 0)
        }
    }

    private func defaultInputChanged() {
        guard !stopped, micEngine == nil else { return }
        restartGeneration += 1
        startReplacementEngine(generation: restartGeneration, attempt: 0)
    }

    private func installDefaultInputListener() {
        guard defaultInputListener == nil else { return }
        let listener: AudioObjectPropertyListenerBlock = { [weak self] _, _ in
            guard let self else { return }
            self.micQueue.async { self.defaultInputChanged() }
        }
        var address = Self.defaultInputAddress
        guard AudioObjectAddPropertyListenerBlock(
            AudioObjectID(kAudioObjectSystemObject), &address, listenerQueue, listener) == noErr else { return }
        defaultInputListener = listener
    }

    private func removeDefaultInputListener() {
        guard let listener = defaultInputListener else { return }
        var address = Self.defaultInputAddress
        AudioObjectRemovePropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &address, listenerQueue, listener)
        defaultInputListener = nil
    }

    private static let defaultInputAddress = AudioObjectPropertyAddress(
        mSelector: kAudioHardwarePropertyDefaultInputDevice,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain)

    private func detachMicEngine() {
        if let configurationObserver { NotificationCenter.default.removeObserver(configurationObserver) }
        configurationObserver = nil
        let engine = micEngine
        micEngine = nil
        engine?.inputNode.removeTap(onBus: 0)
        engine?.stop()
        if let engine { micQueue.asyncAfter(deadline: .now() + 1) { withExtendedLifetime(engine) {} } }
    }

    public func stop() async throws -> RecordedAudio {
        systemTap.stop()
        micQueue.sync {
            stopped = true
            restartGeneration += 1
            removeDefaultInputListener()
            detachMicEngine()
        }
        micTap.close()
        restoreInputVolumeIfNeeded()
        var systemURL = currentSystemURL
        if !systemTap.didReceiveAudio {
            if let systemURL { try? FileManager.default.removeItem(at: systemURL) }
            systemURL = nil
        }
        var offset: TimeInterval = 0
        if let systemStart = systemTap.firstBufferAt, let micStart = micTap.firstBufferAt {
            offset = micStart.timeIntervalSince(systemStart)
        }
        let audio = RecordedAudio(systemAudioURL: systemURL, micURL: currentMicURL,
                                  micStartOffset: offset)
        currentSystemURL = nil
        currentMicURL = nil
        return audio
    }

    public func setPaused(_ paused: Bool) {
        micTap.setPaused(paused)
        systemTap.setPaused(paused)
    }

    private func restoreInputVolumeIfNeeded() {
        guard let previous = restoreInputVolume else { return }
        restoreInputVolume = nil
        InputDeviceVolume.set(previous)
    }

    public func micLevels() -> AsyncStream<Float> {
        AsyncStream(bufferingPolicy: .bufferingNewest(1)) { micTap.subscribe($0) }
    }

    public func systemLevel() -> Float {
        systemTap.takeLevel()
    }

    static func openMicFile(directory: URL, meetingID: String,
                            format: AVAudioFormat) throws -> (URL, AVAudioFile) {
        let compressed = directory.appendingPathComponent("\(meetingID)-mic.m4a")
        let settings: [String: Any] = [
            AVFormatIDKey: kAudioFormatMPEG4AAC,
            AVSampleRateKey: format.sampleRate,
            AVNumberOfChannelsKey: Int(format.channelCount)
        ]
        if let file = try? AVAudioFile(forWriting: compressed, settings: settings),
           file.processingFormat == format {
            return (compressed, file)
        }
        try? FileManager.default.removeItem(at: compressed)
        let raw = directory.appendingPathComponent("\(meetingID)-mic.caf")
        return (raw, try AVAudioFile(forWriting: raw, settings: format.settings))
    }

    static func meterLevel(of buffer: AVAudioPCMBuffer) -> Float {
        guard let samples = buffer.floatChannelData?[0] else { return 0 }
        let count = Int(buffer.frameLength)
        guard count > 0 else { return 0 }
        var sum: Float = 0
        for index in 0..<count { sum += samples[index] * samples[index] }
        return meterLevel(rms: (sum / Float(count)).squareRoot())
    }

    public static func meterLevel(rms: Float) -> Float {
        guard rms > 0 else { return 0 }
        let decibels = 20 * log10(rms)
        return min(max((decibels + 50) / 50, 0), 1)
    }
}
