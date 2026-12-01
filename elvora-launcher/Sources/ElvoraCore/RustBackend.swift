import Foundation

/// Runs the Rust conversion backend (`rust/core`) as a child process. The backend owns the
/// byte-level work: unwrapping SELF containers, reading and unpacking .ffpfsc PFS/PFSC images and
/// zip dumps, and writing a relinked executable's patches and output resolution. Swift keeps the
/// interface and the app bundle.
public enum RustBackend {
    public static let executableName = "elvora-backend"

    public struct Failure: LocalizedError {
        public let message: String
        public init(_ message: String) { self.message = message }
        public var errorDescription: String? { message }
    }

    /// The backend stopped because the interface asked it to; nothing it wrote is left.
    public struct Cancelled: Error {
        public init() {}
    }

    /// What the backend read from an archive, before anything is written.
    public struct PlanRead {
        public let files: Int
        public let size: Int64
        public let strip: String
        public let looksLikeGame: Bool
        public let refused: [String]
        public let titleID: String?
        public let version: String?
        public let problem: ArchiveProblem?
        public let titleName: String?
        public let icon: Data?
    }

    /// CONCORDIA_BACKEND, the app bundle's Resources, the executable's folder, then the source
    /// checkout's cargo output (so `swift run` and `swift test` work after `scripts/build-rust.sh`).
    public static func locate() -> URL? {
        var candidates: [URL] = []
        if let path = ProcessInfo.processInfo.environment["CONCORDIA_BACKEND"], !path.isEmpty {
            candidates.append(URL(fileURLWithPath: path))
        }
        if let app = ProcessInfo.processInfo.environment["ELVORA_APP"], !app.isEmpty {
            candidates.append(URL(fileURLWithPath: app).appendingPathComponent("Contents/Resources/\(executableName)"))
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
        candidates.append(root.appendingPathComponent("rust/target/debug/\(executableName)"))
        candidates.append(root.appendingPathComponent("rust/target/release/\(executableName)"))
        return candidates.first { FileManager.default.isExecutableFile(atPath: $0.path) }
    }

    private struct Said {
        let status: Int32
        /// Raw stdout: a JSON listing or an entry's extracted bytes.
        let output: Data
        let error: String
    }

    /// Runs the backend, its `progress <done> <total>` lines on the error stream passed to
    /// `progress`, and a stop asked for through `cancelled` written to its input.
    private static func run(_ arguments: [String], progress: ((Int64, Int64) -> Void)? = nil, cancelled: (() -> Bool)? = nil) throws -> Said {
        guard let executable = locate() else {
            throw Failure("the Rust conversion backend is missing: run scripts/build-rust.sh or set CONCORDIA_BACKEND")
        }
        let process = Process()
        let input = Pipe()
        let output = Pipe()
        let errors = Pipe()
        process.executableURL = executable
        process.arguments = arguments
        process.standardInput = input
        process.standardOutput = output
        process.standardError = errors
        do {
            try process.run()
        } catch {
            throw Failure("cannot start the Rust conversion backend at \(executable.path): \(error.localizedDescription)")
        }
        let lock = NSLock()
        var lines: [String] = []
        let finished = DispatchSemaphore(value: 0)
        DispatchQueue.global().async {
            let handle = errors.fileHandleForReading
            var buffer = Data()
            func take(_ line: String) {
                if line.hasPrefix("progress ") {
                    let parts = line.split(separator: " ")
                    if parts.count == 3, let done = Int64(parts[1]), let whole = Int64(parts[2]) {
                        progress?(done, whole)
                    }
                    return
                }
                if line == "cancelled" { return }
                lock.lock()
                lines.append(line)
                lock.unlock()
            }
            while true {
                let chunk = handle.availableData
                if chunk.isEmpty { break }
                buffer.append(chunk)
                while let newline = buffer.firstIndex(of: 0x0A) {
                    take(String(decoding: buffer[buffer.startIndex..<newline], as: UTF8.self))
                    buffer.removeSubrange(buffer.startIndex...newline)
                }
            }
            if !buffer.isEmpty { take(String(decoding: buffer, as: UTF8.self)) }
            finished.signal()
        }
        if let cancelled {
            DispatchQueue.global().async {
                while process.isRunning {
                    if cancelled() {
                        try? input.fileHandleForWriting.write(contentsOf: Data("cancel\n".utf8))
                        break
                    }
                    Thread.sleep(forTimeInterval: 0.025)
                }
            }
        }
        let data = output.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        finished.wait()
        try? input.fileHandleForWriting.close()
        lock.lock()
        let said = lines
        lock.unlock()
        let status = process.terminationStatus
        if status == 3 { throw Cancelled() }
        return Said(status: status,
                    output: data,
                    error: said.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines))
    }

    private static func failed(_ said: Said) -> Failure {
        Failure(said.error.isEmpty ? "the Rust conversion backend failed (\(said.status))" : said.error)
    }

    /// Unwraps `input` into `output`; returns the ELF's size. Refuses when the Rust backend is
    /// not built, rather than silently falling back to a second implementation.
    @discardableResult
    public static func unwrapSelf(_ input: URL, to output: URL) throws -> Int {
        try FileManager.default.createDirectory(at: output.deletingLastPathComponent(),
                                                withIntermediateDirectories: true)
        let said = try run(["unwrap-self", input.path, output.path])
        guard said.status == 0 else { throw failed(said) }
        let attributes = try FileManager.default.attributesOfItem(atPath: output.path)
        return (attributes[.size] as? NSNumber)?.intValue ?? 0
    }

    /// What the zip or .ffpfsc at `url` holds; its icon, when the archive has one, comes back too.
    public static func plan(_ url: URL) throws -> PlanRead {
        let icon = FileManager.default.temporaryDirectory
            .appendingPathComponent("elvora-plan-\(UUID().uuidString).png")
        let said = try run(["plan", url.path, icon.path])
        let picture = FileManager.default.fileExists(atPath: icon.path) ? (try? Data(contentsOf: icon)) : nil
        try? FileManager.default.removeItem(at: icon)
        guard said.status == 0 else { throw failed(said) }
        guard let object = (try? JSONSerialization.jsonObject(with: said.output)) as? [String: Any] else {
            throw Failure("the Rust conversion backend said nothing it could read")
        }
        let size: Int64 = (object["size"] as? NSNumber)?.int64Value ?? 0
        return PlanRead(files: (object["files"] as? NSNumber)?.intValue ?? 0,
                        size: size,
                        strip: object["strip"] as? String ?? "",
                        looksLikeGame: object["looksLikeGame"] as? Bool ?? false,
                        refused: object["refused"] as? [String] ?? [],
                        titleID: object["titleId"] as? String,
                        version: object["version"] as? String,
                        problem: (object["problem"] as? String).flatMap(ArchiveProblem.init(rawValue:)),
                        titleName: object["titleName"] as? String,
                        icon: picture)
    }

    /// Unpacks `url` into `into`, reporting the bytes written, stopping when `cancelled` says so.
    public static func unpack(_ url: URL, into: URL, progress: ((Int64, Int64) -> Void)? = nil, cancelled: (() -> Bool)? = nil) throws {
        let said = try run(["unpack", url.path, into.path], progress: progress, cancelled: cancelled)
        guard said.status == 0 else { throw failed(said) }
    }

    /// Applies the patches in `patches` to `eboot`; returns (name, state) pairs.
    public static func applyPatches(_ patches: URL, to eboot: URL) throws -> [(String, String)] {
        let said = try run(["apply-patches", patches.path, eboot.path])
        guard said.status == 0 else { throw failed(said) }
        guard let list = (try? JSONSerialization.jsonObject(with: said.output)) as? [[String]] else {
            throw Failure("the Rust conversion backend said nothing it could read")
        }
        return list.compactMap { pair in pair.count == 2 ? (pair[0], pair[1]) : nil }
    }

    /// The file offsets of the executable's width and height values, or nil when it does not match.
    public static func resolutionOffsets(_ patches: URL, in eboot: URL) throws -> (width: Int, height: Int)? {
        let said = try run(["resolution-offsets", patches.path, eboot.path])
        guard said.status == 0 else { throw failed(said) }
        guard let object = (try? JSONSerialization.jsonObject(with: said.output)) as? [String: Any],
              let width = (object["width"] as? NSNumber)?.intValue,
              let height = (object["height"] as? NSNumber)?.intValue else {
            return nil
        }
        return (width, height)
    }

    /// Writes an output resolution into the executable's width and height values.
    public static func writeResolution(_ resolution: String, patches: URL, to eboot: URL) throws {
        let said = try run(["write-resolution", patches.path, eboot.path, resolution])
        guard said.status == 0 else { throw failed(said) }
    }

    /// The pak's version, mount point and entry paths, as JSON from `pak-list`.
    public static func pakList(_ url: URL) throws -> Data {
        let said = try run(["pak-list", url.path])
        guard said.status == 0 else { throw failed(said) }
        return said.output
    }

    /// One entry's extracted bytes from `pak-read`. The Rust codec bounds the read by the file's
    /// declared entry size, so a malformed pak cannot make this allocate without limit.
    public static func pakRead(_ url: URL, path: String) throws -> Data {
        let said = try run(["pak-read", url.path, "--path", path])
        guard said.status == 0 else { throw failed(said) }
        return said.output
    }
}
