import XCTest
@testable import ConcordiaCore

/// The launcher's secrets in a file of this user's own, 0600, instead of the Keychain: the
/// launcher is signed ad hoc, so macOS would ask for the Mac's password after every update.
final class FileVaultTests: XCTestCase {
    private func folder() -> URL {
        FileManager.default.temporaryDirectory.appendingPathComponent("file-vault-\(UUID().uuidString.prefix(8))")
    }

    func testKeepsReplacesAndForgetsAnItem() throws {
        let vault = FileVault(file: folder().appendingPathComponent("sessions.json"))
        XCTAssertNil(vault.read("session.a"))
        XCTAssertTrue(vault.write(Data("first".utf8), for: "session.a"))
        XCTAssertEqual(vault.read("session.a"), Data("first".utf8))
        XCTAssertTrue(vault.write(Data("second".utf8), for: "session.a"))
        XCTAssertEqual(vault.read("session.a"), Data("second".utf8))
        XCTAssertTrue(vault.write(nil, for: "session.a"))
        XCTAssertNil(vault.read("session.a"))
        XCTAssertTrue(vault.write(Data("kept".utf8), for: "session.b"))
        XCTAssertEqual(vault.read("session.b"), Data("kept".utf8), "one item goes, not the others")
    }

    func testTheFileAndItsFolderAreOnlyThisUsers() throws {
        let file = folder().appendingPathComponent("e2ee.json")
        let vault = FileVault(file: file)
        XCTAssertTrue(vault.write(Data("keys".utf8), for: "device.p.u"))
        let attributes = try FileManager.default.attributesOfItem(atPath: file.path)
        XCTAssertEqual((attributes[.posixPermissions] as? NSNumber)?.intValue, 0o600)
        let folderAttributes = try FileManager.default.attributesOfItem(atPath: file.deletingLastPathComponent().path)
        XCTAssertEqual((folderAttributes[.posixPermissions] as? NSNumber)?.intValue, 0o700)
    }

    func testASecondVaultOnTheSameFileSeesWhatTheFirstWrote() throws {
        let file = folder().appendingPathComponent("sessions.json")
        XCTAssertTrue(FileVault(file: file).write(Data("kept".utf8), for: "session.a"))
        XCTAssertEqual(FileVault(file: file).read("session.a"), Data("kept".utf8), "what is on disk, not what one instance remembers")
    }

    func testAnEmptyFileMeansTheMoveFromTheKeychainHappened() throws {
        let file = folder().appendingPathComponent("sessions.json")
        let vault = FileVault(file: file)
        vault.ensureFile()
        XCTAssertTrue(FileManager.default.fileExists(atPath: file.path), "the move is not done again")
        XCTAssertNil(vault.read("session.a"))
    }
}
