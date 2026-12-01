import Darwin
import Foundation

/// The read-only Xbox compatibility preflight, built into the launcher. It is not a download:
/// `Elvora.app` carries it in `Contents/Resources/xbox-compat`, and a source checkout uses the
/// launcher's Rust workspace output. The launcher runs it on an Xbox Series title's folder and
/// shows what it read; it never maps, patches or starts the image.
public enum XboxPreflight {
    public static let executableName = "xbox-compat"

    /// A report is text on a pipe: anything past this is not a report, and is cut rather than
    /// held in memory whole.
    public static let largestReport = 8 << 20

    public struct Failure: LocalizedError, Equatable {
        public let message: String
        public init(_ message: String) { self.message = message }
        public var errorDescription: String? { message }
    }

    /// One run the caller can stop. Cancelling terminates the child, not only the waiting task,
    /// so closing the panel or pressing Retry does not leave a scan behind.
    public final class Run: @unchecked Sendable {
        private let lock = NSLock()
        private var process: Process?
        private var cancelled = false
        private var timedOut = false
        private var limitReached = false

        public init() {}

        public func cancel() {
            lock.lock()
            cancelled = true
            let process = self.process
            self.process = nil
            lock.unlock()
            if let process { stop(process) }
        }

        /// Called once the child is running: false when the run was cancelled while it started.
        fileprivate func attach(_ process: Process) -> Bool {
            lock.lock()
            defer { lock.unlock() }
            guard !cancelled else { return false }
            self.process = process
            return true
        }

        fileprivate func detach() {
            lock.lock()
            process = nil
            lock.unlock()
        }

        /// Ends a child that outlived its time; a child that already exited is not a timeout.
        fileprivate func timeOut() {
            lock.lock()
            let running = process?.isRunning == true
            if running { timedOut = true }
            let process = running ? self.process : nil
            self.process = nil
            lock.unlock()
            if let process { stop(process) }
        }

        /// The report went past the cap: the child is stopped, not read into memory whole.
        fileprivate func reachedLimit() {
            lock.lock()
            let process = self.process
            limitReached = true
            self.process = nil
            lock.unlock()
            if let process { stop(process) }
        }

        /// SIGTERM first, then SIGKILL for a child that ignores it, so the deadline is absolute.
        fileprivate func stop(_ process: Process) {
            guard process.isRunning else { return }
            process.terminate()
            let pid = process.processIdentifier
            DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + 2) {
                if process.isRunning { kill(pid, SIGKILL) }
            }
        }

        fileprivate var wasCancelled: Bool {
            lock.lock()
            defer { lock.unlock() }
            return cancelled
        }

        fileprivate var didTimeOut: Bool {
            lock.lock()
            defer { lock.unlock() }
            return timedOut
        }

        fileprivate var hitLimit: Bool {
            lock.lock()
            defer { lock.unlock() }
            return limitReached
        }
    }

    /// ELVORA_XBOX, the app bundle's Resources, the executable's folder, then the workspace's
    /// release and debug output (so `swift run` and `swift test` work after `scripts/build-rust.sh`).
    public static func locate() -> URL? {
        var candidates: [URL] = []
        if let path = ProcessInfo.processInfo.environment["ELVORA_XBOX"], !path.isEmpty {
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
        candidates.append(root.appendingPathComponent("rust/target/release/\(executableName)"))
        candidates.append(root.appendingPathComponent("rust/target/debug/\(executableName)"))
        return candidates.first { FileManager.default.isExecutableFile(atPath: $0.path) }
    }

    /// The report `xbox-compat` prints for `folder` (a dump folder or one of its files). The
    /// process is stopped after `timeout` seconds, and a `run` given here can stop it sooner.
    public static func report(for folder: URL, timeout: TimeInterval = 120, run: Run? = nil, executable: URL? = nil) throws -> String {
        try execute(for: folder, arguments: [folder.path], timeout: timeout, run: run, executable: executable, largest: largestReport)
    }

    /// The launcher's title metadata for `folder`, from `xbox-compat --json`. The tool prints
    /// `null` for a folder with no Xbox title, so a valid answer is not an error.
    public static func metadata(for folder: URL, timeout: TimeInterval = 15, executable: URL? = nil) throws -> Data {
        let text = try execute(for: folder,
                               arguments: ["--json", folder.path],
                               timeout: timeout,
                               run: nil,
                               executable: executable,
                               largest: 2 << 20)
        return Data(text.utf8)
    }

    private static func execute(for folder: URL, arguments: [String], timeout: TimeInterval, run: Run?, executable: URL?, largest: Int) throws -> String {
        guard let tool = executable ?? locate() else {
            throw Failure("the Xbox preflight is missing: run scripts/build-rust.sh or set ELVORA_XBOX")
        }
        guard FileManager.default.fileExists(atPath: folder.path) else {
            throw Failure("\(folder.lastPathComponent) is no longer there")
        }
        let state = run ?? Run()
        let process = Process()
        let output = Pipe()
        process.executableURL = tool
        process.arguments = arguments
        // One pipe for both: the tool's refusals are as useful to show as its report.
        process.standardOutput = output
        process.standardError = output
        do {
            try process.run()
        } catch {
            throw Failure("cannot start the Xbox preflight at \(tool.path): \(error.localizedDescription)")
        }
        // A cancel that came in while the process started wins before any output is read.
        guard state.attach(process) else {
            state.stop(process)
            process.waitUntilExit()
            throw Failure("the Xbox preflight was stopped")
        }
        let watchdog = DispatchWorkItem { state.timeOut() }
        DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + timeout, execute: watchdog)
        defer {
            watchdog.cancel()
            state.detach()
        }
        // Read first, in bounded chunks: waiting before draining a full pipe would deadlock the
        // child, and reading to EOF would let a runaway report take as much memory as it likes.
        let handle = output.fileHandleForReading
        var data = Data()
        while data.count <= largest {
            let chunk: Data
            do {
                guard let read = try handle.read(upToCount: 64 * 1024), !read.isEmpty else { break }
                chunk = read
            } catch {
                state.stop(process)
                break
            }
            data.append(chunk)
        }
        if data.count > largest {
            data = Data(data.prefix(largest))
            state.reachedLimit()
        }
        process.waitUntilExit()
        let text = String(decoding: data, as: UTF8.self)
            .trimmingCharacters(in: .whitespacesAndNewlines)
        if state.wasCancelled { throw Failure("the Xbox preflight was stopped") }
        if state.didTimeOut {
            let seconds = max(1, Int(timeout.rounded()))
            throw Failure("the Xbox preflight took longer than \(seconds) seconds and was stopped"
                          + (text.isEmpty ? "" : ":\n\n\(text)"))
        }
        if state.hitLimit {
            throw Failure("the Xbox preflight's report was larger than \(largest / (1 << 20)) MB and was stopped")
        }
        guard process.terminationStatus == 0 else {
            throw Failure(text.isEmpty ? "the Xbox preflight stopped (\(process.terminationStatus))" : text)
        }
        guard !text.isEmpty else { throw Failure("the Xbox preflight said nothing") }
        return text
    }
}
