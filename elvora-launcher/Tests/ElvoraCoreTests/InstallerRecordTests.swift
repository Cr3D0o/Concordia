import Foundation
import XCTest
@testable import ElvoraCore

final class InstallerRecordTests: XCTestCase {
    private var bundle: URL!

    override func setUpWithError() throws {
        bundle = FileManager.default.temporaryDirectory.appendingPathComponent("record-\(UUID().uuidString).app")
        try FileManager.default.createDirectory(at: bundle.appendingPathComponent("Contents/MacOS"), withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: bundle.appendingPathComponent("Contents/Resources"), withIntermediateDirectories: true)
        try Data().write(to: bundle.appendingPathComponent("Contents/MacOS/eboot"))
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: bundle)
    }

    private func write(_ name: String) throws {
        let record = InstallRecord(source: "/games/My Game", titleID: "PPSA00001", toolkit: "1.0", date: Date(timeIntervalSince1970: 1_700_000_000))
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        try encoder.encode(record).write(to: bundle.appendingPathComponent("Contents/Resources/\(name)"))
    }

    func testReadsAndMovesAPreRenameRecord() throws {
        try write(Installer.legacyRecordName)

        let record = Installer.record(of: bundle)
        XCTAssertEqual(record?.titleID, "PPSA00001")
        XCTAssertTrue(FileManager.default.fileExists(atPath: bundle.appendingPathComponent("Contents/Resources/\(Installer.recordName)").path))
        XCTAssertFalse(FileManager.default.fileExists(atPath: bundle.appendingPathComponent("Contents/Resources/\(Installer.legacyRecordName)").path))
    }

    func testPrefersTheCurrentRecord() throws {
        try write(Installer.recordName)
        try Data("not a record".utf8).write(to: bundle.appendingPathComponent("Contents/Resources/\(Installer.legacyRecordName)"))

        XCTAssertEqual(Installer.record(of: bundle)?.titleID, "PPSA00001")
    }

    func testFallsBackWhenTheCurrentRecordIsUnreadable() throws {
        try write(Installer.legacyRecordName)
        try Data("not a record".utf8).write(to: bundle.appendingPathComponent("Contents/Resources/\(Installer.recordName)"))

        XCTAssertEqual(Installer.record(of: bundle)?.titleID, "PPSA00001")
        XCTAssertEqual(Installer.record(of: bundle)?.titleID, "PPSA00001", "the fallback replaced the unreadable file")
    }

    func testNoRecordWithoutTheExecutable() throws {
        try write(Installer.recordName)
        try FileManager.default.removeItem(at: bundle.appendingPathComponent("Contents/MacOS/eboot"))
        XCTAssertNil(Installer.record(of: bundle))
    }
}
