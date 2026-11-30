import Foundation
import XCTest
@testable import ElvoraCore

final class LegacyBrandTests: XCTestCase {
    private var support: URL!

    override func setUpWithError() throws {
        support = FileManager.default.temporaryDirectory.appendingPathComponent("LegacyBrand-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: support, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: support)
    }

    private func write(_ text: String, to url: URL) throws {
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(text.utf8).write(to: url)
    }

    private func read(_ url: URL) throws -> String {
        try String(contentsOf: url, encoding: .utf8)
    }

    func testMovesTheOldFolderWhenNoNewOneExists() throws {
        let old = support.appendingPathComponent(LegacyBrand.oldName)
        let profile = old.appendingPathComponent("Profiles/profiles.json")
        try write("profiles", to: profile)

        LegacyBrand.migrateSupportFolder(in: support)

        let moved = support.appendingPathComponent(LegacyBrand.newName).appendingPathComponent("Profiles/profiles.json")
        XCTAssertEqual(try read(moved), "profiles")
        XCTAssertFalse(FileManager.default.fileExists(atPath: old.path), "the old folder is moved, not copied")
    }

    func testBringsMissingChildrenIntoAnExistingNewFolder() throws {
        let old = support.appendingPathComponent(LegacyBrand.oldName)
        let fresh = support.appendingPathComponent(LegacyBrand.newName)
        try write("old profile", to: old.appendingPathComponent("Profiles/profiles.json"))
        try write("old picture", to: old.appendingPathComponent("Pictures/old.png"))
        try write("new settings", to: fresh.appendingPathComponent("settings.json"))
        try write("new profile", to: fresh.appendingPathComponent("Profiles/profiles.json"))

        LegacyBrand.migrateSupportFolder(in: support)

        XCTAssertEqual(try read(fresh.appendingPathComponent("Profiles/profiles.json")), "new profile", "an existing file wins")
        XCTAssertEqual(try read(fresh.appendingPathComponent("Pictures/old.png")), "old picture", "a missing child comes over")
        XCTAssertEqual(try read(fresh.appendingPathComponent("settings.json")), "new settings")
    }

    func testLeavesEverythingAloneWithoutAnOldFolder() throws {
        LegacyBrand.migrateSupportFolder(in: support)
        XCTAssertFalse(FileManager.default.fileExists(atPath: support.appendingPathComponent(LegacyBrand.newName).path))
    }

    func testMovesTheOldScreenshotFolder() throws {
        let old = support.appendingPathComponent(LegacyBrand.oldName)
        try write("shot", to: old.appendingPathComponent("PPSA00001-1.png"))

        LegacyBrand.migrateScreenshots(in: support)

        let moved = support.appendingPathComponent(LegacyBrand.newName).appendingPathComponent("PPSA00001-1.png")
        XCTAssertEqual(try read(moved), "shot")
        XCTAssertFalse(FileManager.default.fileExists(atPath: old.path))
    }

    func testBringsOldScreenshotsIntoAnExistingNewFolder() throws {
        let old = support.appendingPathComponent(LegacyBrand.oldName)
        let fresh = support.appendingPathComponent(LegacyBrand.newName)
        try write("old shot", to: old.appendingPathComponent("PPSA00001-1.png"))
        try write("new shot", to: fresh.appendingPathComponent("PPSA00002-1.png"))

        LegacyBrand.migrateScreenshots(in: support)

        XCTAssertEqual(try read(fresh.appendingPathComponent("PPSA00001-1.png")), "old shot")
        XCTAssertEqual(try read(fresh.appendingPathComponent("PPSA00002-1.png")), "new shot")
    }
}
