import XCTest
@testable import ConcordiaCore

/// Drives the real Rust helper through the Swift client: a fake relinker refuses one module and
/// one option, and the helper retries exactly as the launcher expects.
final class RustUnlockerTests: XCTestCase {
    func testTheRustHelperRetriesWithoutTheModuleAndTheOption() throws {
        guard let helper = RustUnlocker.locate() else {
            throw XCTSkip("build the Rust helper with scripts/build-rust.sh")
        }
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("rust-unlocker-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }
        let source = root.appendingPathComponent("source")
        try FileManager.default.createDirectory(at: source.appendingPathComponent("sce_module"), withIntermediateDirectories: true)
        try Data("fake elf".utf8).write(to: source.appendingPathComponent("eboot.bin"))
        try Data("fake module".utf8).write(to: source.appendingPathComponent("sce_module/libbad.prx"))
        try Data("fake module".utf8).write(to: source.appendingPathComponent("sce_module/libflag.prx"))

        let relinker = root.appendingPathComponent("relinker")
        let script = """
        #!/bin/sh
        set -eu
        out=""
        for arg in "$@"; do out="$arg"; done
        if [ -f "sce_module/libbad.prx" ]; then
          echo "FAIL: cannot convert libbad" >&2
          echo "Input: $(pwd)/sce_module/libbad.prx" >&2
          exit 1
        fi
        case " $* " in
          *" --trace-imports "*)
            echo "FAIL: trace imports unsupported" >&2
            echo "Input: $(pwd)/eboot.bin" >&2
            exit 1
            ;;
        esac
        printf 'Instruction scan | eboot.bin | 50%%\\r' >&2
        mkdir -p "$(dirname "$out")"
        printf 'fake mach-o' > "$out"
        chmod +x "$out"
        """
        try script.write(to: relinker, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: relinker.path)

        let output = root.appendingPathComponent("out")
        let job = RustRelinkJob(id: "PPSA00001", source: source, output: output, relinker: relinker,
                                moduleDirectories: ["."],
                                modules: ["sce_module/libbad.prx", "sce_module/libflag.prx"],
                                flags: ["--trace-imports"], custom: [], background: false)
        let unlocker = RustUnlocker(executable: helper)
        let collected = Collected()
        let result = try unlocker.run(job, progress: { fraction in
            collected.lock.withLock { collected.progress.append(fraction) }
        }, log: { line in
            collected.lock.withLock { collected.logs.append(line) }
        })

        XCTAssertEqual(result.output.path, output.path)
        XCTAssertEqual(result.leftOut.map(\.path), ["sce_module/libbad.prx"])
        XCTAssertEqual(result.leftOut.first?.reason, .notRelinked)
        XCTAssertTrue(result.flags.isEmpty, "the refused option is dropped")
        XCTAssertTrue(FileManager.default.fileExists(atPath: output.appendingPathComponent("eboot").path))
        XCTAssertFalse(FileManager.default.fileExists(atPath: source.appendingPathComponent("sce_module/libbad.prx").path))
        XCTAssertFalse(collected.progress.isEmpty, "progress reaches Swift")
        XCTAssertTrue(collected.logs.contains { $0.contains("left out") })
    }
}

private final class Collected: @unchecked Sendable {
    let lock = NSLock()
    var logs: [String] = []
    var progress: [Double] = []
}
