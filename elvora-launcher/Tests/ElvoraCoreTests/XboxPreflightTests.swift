import XCTest

@testable import ElvoraCore

final class XboxPreflightTests: XCTestCase {
    /// The tool has to be built for this to say anything; the suite skips rather than fails on a
    /// checkout where `scripts/build-rust.sh` has not run yet.
    func testTheBuiltPreflightIsFound() throws {
        guard let url = XboxPreflight.locate() else {
            throw XCTSkip("run scripts/build-rust.sh first")
        }
        XCTAssertEqual(url.lastPathComponent, "xbox-compat")
        XCTAssertTrue(FileManager.default.isExecutableFile(atPath: url.path))
    }

    func testAnEmptyFolderGetsAReport() throws {
        guard XboxPreflight.locate() != nil else {
            throw XCTSkip("run scripts/build-rust.sh first")
        }
        let folder = FileManager.default.temporaryDirectory
            .appendingPathComponent("elvora-xbox-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let report = try XboxPreflight.report(for: folder)
        XCTAssertTrue(report.contains("compatibility report"), report)
    }

    func testACancelledRunStopsBeforeTheReport() throws {
        guard XboxPreflight.locate() != nil else {
            throw XCTSkip("run scripts/build-rust.sh first")
        }
        let folder = FileManager.default.temporaryDirectory
            .appendingPathComponent("elvora-xbox-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let run = XboxPreflight.Run()
        run.cancel()
        XCTAssertThrowsError(try XboxPreflight.report(for: folder, run: run)) { error in
            XCTAssertTrue(error.localizedDescription.contains("stopped"), error.localizedDescription)
        }
    }

    /// A stand-in tool; `exec` keeps the shell from holding the pipe open after its child stops.
    private func makeTool(_ command: String) throws -> (folder: URL, tool: URL) {
        let folder = FileManager.default.temporaryDirectory
            .appendingPathComponent("elvora-xbox-tool-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let tool = folder.appendingPathComponent("slow-xbox")
        try ("#!/bin/sh\n" + command).write(to: tool, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: tool.path)
        return (folder, tool)
    }

    private func makeSlowTool() throws -> (folder: URL, tool: URL) {
        try makeTool("exec sleep 5\n")
    }

    func testAChildThatOutlivesItsDeadlineIsStopped() throws {
        let (folder, tool) = try makeSlowTool()
        defer { try? FileManager.default.removeItem(at: folder) }
        let started = Date()
        XCTAssertThrowsError(try XboxPreflight.report(for: folder, timeout: 0.4, executable: tool)) { error in
            XCTAssertTrue(error.localizedDescription.contains("longer than"), error.localizedDescription)
        }
        XCTAssertLessThan(Date().timeIntervalSince(started), 3)
    }

    func testACancelWhileTheReportRunsStopsTheChild() throws {
        let (folder, tool) = try makeSlowTool()
        defer { try? FileManager.default.removeItem(at: folder) }
        let run = XboxPreflight.Run()
        DispatchQueue.global().asyncAfter(deadline: .now() + 0.2) { run.cancel() }
        let started = Date()
        XCTAssertThrowsError(try XboxPreflight.report(for: folder, timeout: 5, run: run, executable: tool)) { error in
            XCTAssertTrue(error.localizedDescription.contains("stopped"), error.localizedDescription)
        }
        XCTAssertLessThan(Date().timeIntervalSince(started), 3)
    }

    func testAReportPastTheCapIsStopped() throws {
        let (folder, tool) = try makeTool("exec head -c 9000000 /dev/zero\n")
        defer { try? FileManager.default.removeItem(at: folder) }
        XCTAssertThrowsError(try XboxPreflight.report(for: folder, timeout: 5, executable: tool)) { error in
            XCTAssertTrue(error.localizedDescription.contains("larger than"), error.localizedDescription)
        }
    }

    func testAFolderThatIsGoneIsReportedAsAFailure() throws {
        guard XboxPreflight.locate() != nil else {
            throw XCTSkip("run scripts/build-rust.sh first")
        }
        XCTAssertThrowsError(try XboxPreflight.report(for: URL(fileURLWithPath: "/nonexistent/Elvora-xbox-test"))) { error in
            XCTAssertFalse(error.localizedDescription.isEmpty)
        }
    }
}
