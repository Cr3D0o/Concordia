import Foundation

/// Runs the Rust conversion backend (`rust/core`) as a child process. The backend owns the
/// byte-level work: unwrapping SELF containers today, and the conversion/decoding steps that
/// move out of Swift next. Swift keeps the interface and the app bundle.
public enum RustBackend {
    public static let executableName = "concordia-backend"

    public struct Failure: LocalizedError {
        public let message: String
        public init(_ message: String) { self.message = message }
        public var errorDescription: String? { message }
    }

    /// CONCORDIA_BACKEND, the app bundle's Resources, the executable's folder, then the source
    /// checkout's cargo output (so `swift run` and `swift test` work after `scripts/build-rust.sh`).
    public static func locate() -> URL? {
        var candidates: [URL] = []
        if let path = ProcessInfo.processInfo.environment["CONCORDIA_BACKEND"], !path.isEmpty {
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
        candidates.append(root.appendingPathComponent("rust/core/target/release/\(executableName)"))
        candidates.append(root.appendingPathComponent("rust/core/target/debug/\(executableName)"))
        return candidates.first { FileManager.default.isExecutableFile(atPath: $0.path) }
    }

    /// Unwraps `input` into `output`; returns the ELF's size. Refuses when the Rust backend is
    /// not built, rather than silently falling back to a second implementation.
    @discardableResult
    public static func unwrapSelf(_ input: URL, to output: URL) throws -> Int {
        guard let executable = locate() else {
            throw Failure("the Rust conversion backend is missing: run scripts/build-rust.sh or set CONCORDIA_BACKEND")
        }
        try FileManager.default.createDirectory(at: output.deletingLastPathComponent(),
                                                withIntermediateDirectories: true)
        let process = Process()
        process.executableURL = executable
        process.arguments = ["unwrap-self", input.path, output.path]
        process.standardOutput = FileHandle.nullDevice
        let errors = Pipe()
        process.standardError = errors
        do {
            try process.run()
        } catch {
            throw Failure("cannot start the Rust conversion backend at \(executable.path): \(error.localizedDescription)")
        }
        process.waitUntilExit()
        let data = errors.fileHandleForReading.readDataToEndOfFile()
        let said = String(data: data, encoding: .utf8)?
            .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        guard process.terminationStatus == 0 else {
            throw Failure(said.isEmpty
                ? "the Rust conversion backend failed (\(process.terminationStatus))"
                : said)
        }
        let attributes = try FileManager.default.attributesOfItem(atPath: output.path)
        return (attributes[.size] as? NSNumber)?.intValue ?? 0
    }
}
