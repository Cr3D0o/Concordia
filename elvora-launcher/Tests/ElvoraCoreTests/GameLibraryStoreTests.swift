import Foundation
import XCTest
@testable import ElvoraCore

final class GameLibraryStoreTests: XCTestCase {
    private var root: URL!

    override func setUpWithError() throws {
        root = FileManager.default.temporaryDirectory.appendingPathComponent("GameLibraryStore-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: root)
    }

    func testMovesTheOldConcordiaStoreOnFirstUse() throws {
        let old = root.appendingPathComponent(GameLibrary.legacyStoreName)
        try FileManager.default.createDirectory(at: old.appendingPathComponent("Data"), withIntermediateDirectories: true)
        try Data("save".utf8).write(to: old.appendingPathComponent("Data/save.bin"))
        try Data("dump".utf8).write(to: root.appendingPathComponent("eboot.bin"))

        let store = GameLibrary.store(in: root)

        XCTAssertEqual(store.lastPathComponent, GameLibrary.storeName)
        XCTAssertEqual(try String(contentsOf: store.appendingPathComponent("Data/save.bin"), encoding: .utf8), "save")
        XCTAssertFalse(FileManager.default.fileExists(atPath: old.path))
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("eboot.bin"), encoding: .utf8), "dump", "the game dump is untouched")
    }

    func testKeepsAnExistingElvoraStore() throws {
        let current = root.appendingPathComponent(GameLibrary.storeName)
        try FileManager.default.createDirectory(at: current, withIntermediateDirectories: true)

        XCTAssertEqual(GameLibrary.store(in: root).path, current.path)
    }

    func testBringsMissingFilesFromAnOldStoreIntoAnExistingOne() throws {
        let current = root.appendingPathComponent(GameLibrary.storeName)
        let old = root.appendingPathComponent(GameLibrary.legacyStoreName)
        try FileManager.default.createDirectory(at: current.appendingPathComponent("Data"), withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: old.appendingPathComponent("Data"), withIntermediateDirectories: true)
        try Data("new".utf8).write(to: current.appendingPathComponent("Data/save.bin"))
        try Data("old".utf8).write(to: old.appendingPathComponent("Data/old-save.bin"))

        let store = GameLibrary.store(in: root)

        XCTAssertEqual(store.path, current.path)
        XCTAssertEqual(try String(contentsOf: current.appendingPathComponent("Data/save.bin"), encoding: .utf8), "new")
        XCTAssertEqual(try String(contentsOf: current.appendingPathComponent("Data/old-save.bin"), encoding: .utf8), "old")
    }

    func testSkipsBothOldAndNewStoresWhenScanning() {
        XCTAssertTrue(GameLibrary.isStorePath(".Elvora/Data/save.bin"))
        XCTAssertTrue(GameLibrary.isStorePath(".Concordia/Games/game.app"))
        XCTAssertFalse(GameLibrary.isStorePath("eboot.bin"))
        XCTAssertFalse(GameLibrary.isStorePath(".ElvoraBackup/save.bin"))
    }
}
