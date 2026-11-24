import Foundation

/// One relink handed to the Rust helper: the source tree the launcher unwrapped, where the
/// relinker writes, and the options it may pass.
public struct RustRelinkJob: Sendable {
    public var id: String
    public var source: URL
    public var output: URL
    public var relinker: URL
    public var moduleDirectories: [String]
    public var modules: [String]
    public var flags: [String]
    public var custom: [String]
    public var background: Bool

    public init(id: String, source: URL, output: URL, relinker: URL, moduleDirectories: [String],
                modules: [String], flags: [String], custom: [String], background: Bool) {
        self.id = id
        self.source = source
        self.output = output
        self.relinker = relinker
        self.moduleDirectories = moduleDirectories
        self.modules = modules
        self.flags = flags
        self.custom = custom
        self.background = background
    }
}

/// What the Rust helper made: its output folder, the modules the relinker could not convert,
/// and the options it actually used (a refused option is dropped).
public struct RustRelinkResult: Sendable {
    public var output: URL
    public var leftOut: [LeftOutModule]
    public var flags: [RelinkerFlag]
    public var custom: [String]

    public init(output: URL, leftOut: [LeftOutModule], flags: [RelinkerFlag], custom: [String]) {
        self.output = output
        self.leftOut = leftOut
        self.flags = flags
        self.custom = custom
    }
}

public struct RustUnlockerError: LocalizedError, Sendable {
    public let message: String
    public let cancelled: Bool

    public init(_ message: String, cancelled: Bool = false) {
        self.message = message
        self.cancelled = cancelled
    }

    public var errorDescription: String? { message }
}

/// Runs the Rust relink helper (rust/unlocker) as a child process. The helper owns the relinker
/// process: progress parsing, retrying without a module it cannot convert, dropping an option it
/// refuses, and pause/resume/cancel. The launcher keeps the cache and the app bundle.
public final class RustUnlocker: @unchecked Sendable {
    public static let executableName = "concordia-unlocker"

    private let executable: URL
    private let lock = NSLock()
    private var process: Process?
    private var input: FileHandle?
    private var pending = Data()
    private var cancelled = false
    private var result: RustRelinkResult?
    private var failure: RustUnlockerError?

    public init(executable: URL) {
        self.executable = executable
    }

    /// CONCORDIA_UNLOCKER, the app bundle's Resources, the executable's folder, then the source
    /// checkout's cargo output (so `swift run` and `swift test` work before the app is bundled).
    public static func locate() -> URL? {
        var candidates: [URL] = []
        if let path = ProcessInfo.processInfo.environment["CONCORDIA_UNLOCKER"], !path.isEmpty {
            candidates.append(URL(fileURLWithPath: path))
        }
        if let resources = Bundle.main.resourceURL {
            candidates.append(resources.appendingPathComponent(executableName))
        }
        if let executable = Bundle.main.executableURL {
            candidates.append(executable.deletingLastPathComponent().appendingPathComponent(executableName))
        }
        let root = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
        candidates.append(root.appendingPathComponent("rust/unlocker/target/release/\(executableName)"))
        candidates.append(root.appendingPathComponent("rust/unlocker/target/debug/\(executableName)"))
        return candidates.first { FileManager.default.isExecutableFile(atPath: $0.path) }
    }

    public func run(_ job: RustRelinkJob, progress: @escaping @Sendable (Double) -> Void,
                    log: @escaping @Sendable (String) -> Void) throws -> RustRelinkResult {
        let process = Process()
        process.executableURL = executable
        let input = Pipe()
        let output = Pipe()
        process.standardInput = input
        process.standardOutput = output
        process.standardError = output

        lock.lock()
        self.process = process
        self.input = input.fileHandleForWriting
        pending.removeAll(keepingCapacity: true)
        cancelled = false
        result = nil
        failure = nil
        lock.unlock()

        defer {
            lock.lock()
            self.process = nil
            self.input = nil
            lock.unlock()
        }

        let handle = output.fileHandleForReading
        handle.readabilityHandler = { [weak self] handle in
            self?.consume(handle.availableData, progress: progress, log: log)
        }
        do {
            try process.run()
        } catch {
            handle.readabilityHandler = nil
            throw RustUnlockerError("cannot start the Rust unlock helper at \(executable.path): \(error.localizedDescription)")
        }
        try send(CommandPayload(type: "relink", job: JobPayload(job)))
        process.waitUntilExit()
        handle.readabilityHandler = nil
        consume(handle.readDataToEndOfFile(), progress: progress, log: log)

        lock.lock()
        let cancelled = self.cancelled
        let result = self.result
        let failure = self.failure
        lock.unlock()
        if cancelled { throw CancellationError() }
        if let failure { throw failure }
        guard let result else {
            throw RustUnlockerError("the Rust unlock helper stopped without a result")
        }
        return result
    }

    public func pause() {
        try? send(["type": "pause"])
    }

    public func resume() {
        try? send(["type": "resume"])
    }

    public func cancel() {
        lock.lock()
        cancelled = true
        let process = self.process
        lock.unlock()
        try? send(["type": "cancel"])
        guard let process, process.isRunning else { return }
        DispatchQueue.global().asyncAfter(deadline: .now() + 2) {
            if process.isRunning { process.terminate() }
        }
    }

    public func setBackground(_ on: Bool) {
        try? send(["type": "background", "on": on])
    }

    private func send(_ command: CommandPayload) throws {
        let data = try JSONEncoder().encode(command)
        try send(data)
    }

    private func send(_ object: [String: Any]) throws {
        let data = try JSONSerialization.data(withJSONObject: object)
        try send(data)
    }

    private func send(_ data: Data) throws {
        lock.lock()
        let input = self.input
        lock.unlock()
        guard let input else {
            throw RustUnlockerError("the Rust unlock helper is not running")
        }
        try input.write(contentsOf: data + Data([0x0A]))
    }

    private func consume(_ data: Data, progress: @escaping @Sendable (Double) -> Void,
                         log: @escaping @Sendable (String) -> Void) {
        guard !data.isEmpty else { return }
        lock.lock()
        pending.append(data)
        var lines: [Data] = []
        while let newline = pending.firstIndex(of: 0x0A) {
            lines.append(pending[pending.startIndex..<newline])
            pending.removeSubrange(pending.startIndex...newline)
        }
        lock.unlock()
        for line in lines {
            guard let event = try? JSONDecoder().decode(EventPayload.self, from: line) else { continue }
            switch event.type {
            case "progress":
                if let fraction = event.fraction { progress(fraction) }
            case "log":
                if let line = event.line { log(line) }
            case "done":
                let leftOut = (event.leftOut ?? []).map {
                    LeftOutModule($0.path, LeftOutModule.Reason(rawValue: $0.reason) ?? .notRelinked, $0.detail)
                }
                let flags = (event.flags ?? []).compactMap(RelinkerFlag.init(rawValue:))
                let result = RustRelinkResult(output: URL(fileURLWithPath: event.output ?? "", isDirectory: false),
                                              leftOut: leftOut, flags: flags, custom: event.custom ?? [])
                lock.lock()
                self.result = result
                lock.unlock()
            case "error":
                let failure = RustUnlockerError(event.message ?? "the Rust unlock helper failed",
                                                cancelled: event.cancelled ?? false)
                lock.lock()
                self.failure = failure
                lock.unlock()
            default:
                break
            }
        }
    }
}

private struct JobPayload: Encodable {
    let id: String
    let source: String
    let output: String
    let relinker: String
    let moduleDirs: [String]
    let modules: [String]
    let flags: [String]
    let custom: [String]
    let background: Bool

    init(_ job: RustRelinkJob) {
        id = job.id
        source = job.source.path
        output = job.output.path
        relinker = job.relinker.path
        moduleDirs = job.moduleDirectories
        modules = job.modules
        flags = job.flags
        custom = job.custom
        background = job.background
    }

    enum CodingKeys: String, CodingKey {
        case id, source, output, relinker, modules, flags, custom, background
        case moduleDirs = "module_dirs"
    }
}

private struct CommandPayload: Encodable {
    let type: String
    let job: JobPayload?
}

private struct EventPayload: Decodable {
    let type: String
    let id: String?
    let fraction: Double?
    let line: String?
    let output: String?
    let leftOut: [LeftOutPayload]?
    let flags: [String]?
    let custom: [String]?
    let message: String?
    let cancelled: Bool?

    enum CodingKeys: String, CodingKey {
        case type, id, fraction, line, output, flags, custom, message, cancelled
        case leftOut = "left_out"
    }
}

private struct LeftOutPayload: Decodable {
    let path: String
    let reason: String
    let detail: String?
}
