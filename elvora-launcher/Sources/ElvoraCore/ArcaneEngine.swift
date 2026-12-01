import Foundation

/// The ARCANE engine, built into the launcher. It is not a download: `Elvora.app` carries it in
/// `Contents/Resources/arcane`, and a source checkout uses the launcher's Rust workspace output.
public enum ArcaneEngine {
    public static let executableName = "arcane"

    /// ELVORA_ENGINE, the app bundle's Resources, the executable's folder, then the workspace's
    /// release and debug output (so `swift run` and `swift test` work after `scripts/build-rust.sh`).
    public static func locate() -> URL? {
        var candidates: [URL] = []
        if let path = ProcessInfo.processInfo.environment["ELVORA_ENGINE"], !path.isEmpty {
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
        candidates.append(root.appendingPathComponent("rust/target/release/\(executableName)"))
        candidates.append(root.appendingPathComponent("rust/target/debug/\(executableName)"))
        return candidates.first { FileManager.default.isExecutableFile(atPath: $0.path) }
    }

    /// The version the engine reports on its `hello` line, or nil when it is not built. Read once:
    /// Settings → Engine shows it, so the bundled engine is the one that reports itself.
    public static let version: String? = readVersion()

    private static func readVersion() -> String? {
        guard let executable = locate() else { return nil }
        let process = Process()
        let output = Pipe()
        process.executableURL = executable
        process.arguments = ["hello"]
        process.standardOutput = output
        process.standardError = FileHandle.nullDevice
        do {
            try process.run()
        } catch {
            return nil
        }
        let data = output.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0,
              let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              let engine = object["engine"] as? [String: Any] else {
            return nil
        }
        return engine["version"] as? String
    }
}
