import XCTest
@testable import ElvoraCore

/// A small, valid PE32+ image written on disk, enough of it for `xbox-compat --json` to read: a
/// DOS header, one optional header, `.text` and `.idata`, and the module names it imports.
private struct PEImage {
    var data = Data(count: 0x700)

    init(imports: [String] = [], machine: UInt16 = 0x8664) {
        data[0] = 0x4D; data[1] = 0x5A // "MZ"
        put32(0x3C, 0x80)
        put32(0x80, 0x0000_4550) // "PE\0\0"
        put16(0x84, machine)
        put16(0x86, 2)
        put16(0x94, 0xF0)
        put16(0x98, 0x20B)
        put32(0xA8, 0x1000) // entry RVA
        put64(0xB0, 0x1_4000_0000) // image base
        put32(0xD0, 0x3000) // size of image
        put32(0xD4, 0x400) // size of headers
        put16(0xDC, 3) // Windows console subsystem
        put32(0x104, 16) // number of data directories
        put32(0x110, 0x2000) // import directory RVA
        put32(0x114, 40)
        section(0x188, name: ".text", virtualSize: 0x100, virtualAddress: 0x1000, rawSize: 0x200, rawPointer: 0x400, characteristics: 0x6000_0020)
        section(0x1B0, name: ".idata", virtualSize: 0x200, virtualAddress: 0x2000, rawSize: 0x200, rawPointer: 0x600, characteristics: 0x4000_0040)
        for (index, name) in imports.enumerated() {
            let descriptor = 0x600 + index * 20
            let nameAt = 0x640 + index * 0x40
            put32(descriptor + 12, UInt32(0x2000 + (nameAt - 0x600)))
            write(name, at: nameAt)
        }
    }

    mutating func put16(_ offset: Int, _ value: UInt16) {
        data[offset] = UInt8(value & 0xff)
        data[offset + 1] = UInt8(value >> 8)
    }

    mutating func put32(_ offset: Int, _ value: UInt32) {
        for index in 0..<4 { data[offset + index] = UInt8((value >> UInt32(index * 8)) & 0xff) }
    }

    mutating func put64(_ offset: Int, _ value: UInt64) {
        for index in 0..<8 { data[offset + index] = UInt8((value >> UInt64(index * 8)) & 0xff) }
    }

    mutating func write(_ string: String, at offset: Int) {
        var position = offset
        for byte in Array(string.utf8) { data[position] = byte; position += 1 }
    }

    mutating func section(_ offset: Int, name: String, virtualSize: UInt32, virtualAddress: UInt32,
                          rawSize: UInt32, rawPointer: UInt32, characteristics: UInt32) {
        write(name, at: offset)
        put32(offset + 8, virtualSize)
        put32(offset + 12, virtualAddress)
        put32(offset + 16, rawSize)
        put32(offset + 20, rawPointer)
        put32(offset + 36, characteristics)
    }
}

final class XboxMetadataTests: XCTestCase {
    private var root: URL!

    override func setUpWithError() throws {
        try XCTSkipIf(XboxPreflight.locate() == nil, "run scripts/build-rust.sh first")
        root = FileManager.default.temporaryDirectory.appendingPathComponent("elvora-xbox-\\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        if let root { try? FileManager.default.removeItem(at: root) }
    }

    private func write(_ image: PEImage, named name: String, in folder: URL? = nil) throws -> URL {
        let directory = folder ?? root!
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let url = directory.appendingPathComponent(name)
        try image.data.write(to: url)
        return url
    }

    func testGtaViTitleAndIdentifierComeFromTheJsonBridge() throws {
        let folder = root.appendingPathComponent("GTA6")
        _ = try write(PEImage(), named: "game_scarlett_master.exe", in: folder)

        let image = try XCTUnwrap(XboxReader.title(in: folder))
        XCTAssertEqual(image.titleName, "GTA VI")
        XCTAssertEqual(image.identifier, "XBX73854")
        XCTAssertEqual(image.executable, "game_scarlett_master.exe")
        XCTAssertEqual(image.imageBase, 0x1_4000_0000)
        XCTAssertEqual(image.entryRVA, 0x1000)
        XCTAssertEqual(image.entryAddress, 0x1_4000_1000)
        XCTAssertEqual(image.imageSize, 0x3000)
        XCTAssertTrue(image.isX86_64)
        XCTAssertTrue(image.modules.isEmpty)
    }

    func testGdkImportsIdentifyAnXboxBuild() throws {
        let direct = try write(PEImage(imports: ["xgameruntime.dll", "xmem.dll"]), named: "title.exe")
        let image = try XCTUnwrap(XboxReader.at(direct))
        XCTAssertEqual(image.modules, ["xgameruntime.dll", "xmem.dll"])
        XCTAssertEqual(image.titleName, "title")

        let folder = root.appendingPathComponent("dump")
        _ = try write(PEImage(imports: ["xgameruntime.dll"]), named: "title.exe", in: folder)
        XCTAssertEqual(XboxReader.title(in: folder)?.executable, "title.exe")
    }

    func testWindowsExecutableIsNotAnXboxTitle() throws {
        let folder = root.appendingPathComponent("windows")
        _ = try write(PEImage(imports: ["kernel32.dll", "user32.dll"]), named: "app.exe", in: folder)
        XCTAssertNil(XboxReader.title(in: folder), "no GDK import means no Xbox title")
    }

    func testNonPEAndTruncatedFilesAreRefused() throws {
        let text = try write(PEImage(), named: "notes.exe")
        try Data("not an executable".utf8).write(to: text)
        XCTAssertNil(XboxReader.at(text))

        var image = PEImage()
        image.data = image.data.prefix(0x100)
        let truncated = try write(image, named: "cut.exe")
        XCTAssertNil(XboxReader.at(truncated))
        XCTAssertNil(XboxReader.title(in: root))
    }

    func testAnotherMachineIsRefused() throws {
        let url = try write(PEImage(machine: 0xAA64), named: "arm.exe")
        XCTAssertNil(XboxReader.at(url))
    }

    func testIdentifierFollowsTheImageNotTheFolder() throws {
        let first = try write(PEImage(), named: "game_scarlett_master.exe", in: root.appendingPathComponent("a"))
        let second = try write(PEImage(), named: "game_scarlett_master.exe", in: root.appendingPathComponent("b"))
        XCTAssertEqual(XboxReader.at(first)?.identifier, XboxReader.at(second)?.identifier)
        var other = PEImage()
        other.put32(0xA8, 0x2000)
        let changed = try write(other, named: "game_scarlett_master.exe", in: root.appendingPathComponent("c"))
        XCTAssertNotEqual(XboxReader.at(first)?.identifier, XboxReader.at(changed)?.identifier)
    }

    func testMissingFieldsAndMalformedJsonAreNotGuessed() {
        XCTAssertThrowsError(try XboxReader.decode(Data("{}".utf8)))
        XCTAssertThrowsError(try XboxReader.decode(Data("not json".utf8)))
        XCTAssertNil(try XboxReader.decode(Data("null".utf8)), "no title is a valid answer")
    }

    func testAnIdentifierThatIsNotTheExpectedFormatIsRefused() {
        let fields = "\"titleName\":\"GTA VI\",\"executable\":\"game_scarlett_master.exe\",\"path\":\"/games/GTA6/game_scarlett_master.exe\",\"imageBase\":5368709120,\"entryRva\":4096,\"imageSize\":12288,\"modules\":[]"
        for identifier in ["XBXgarbage", "XBX1234", "XBX123456", "xbx73854", "XBX7385a"] {
            let json = Data("{\"identifier\":\"\(identifier)\",\(fields)}".utf8)
            XCTAssertThrowsError(try XboxReader.decode(json), identifier)
        }
        let valid = Data("{\"identifier\":\"XBX73854\",\(fields)}".utf8)
        XCTAssertNoThrow(try XboxReader.decode(valid))
    }

    /// A fake `xbox-compat` that records each launch and prints `output`.
    private func fakeTool(_ output: String, loggingTo log: URL) throws -> URL {
        let tool = root.appendingPathComponent("xbox-compat")
        let script = "#!/bin/sh\nprintf x >> '\(log.path)'\nprintf '%s' '\(output)'\n"
        try Data(script.utf8).write(to: tool)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: tool.path)
        return tool
    }

    func testAValidNullOrResultIsCachedAndDoesNotLaunchAgain() throws {
        let folder = root.appendingPathComponent("ordinary-windows")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try Data("MZ".utf8).write(to: folder.appendingPathComponent("app.exe"))
        let log = root.appendingPathComponent("null-launches")
        let tool = try fakeTool("null", loggingTo: log)
        let previous = ProcessInfo.processInfo.environment["ELVORA_XBOX"]
        setenv("ELVORA_XBOX", tool.path, 1)
        defer {
            if let previous { setenv("ELVORA_XBOX", previous, 1) } else { unsetenv("ELVORA_XBOX") }
        }

        XCTAssertNil(XboxReader.title(in: folder))
        XCTAssertNil(XboxReader.title(in: folder))
        XCTAssertEqual(try String(contentsOf: log, encoding: .utf8).count, 1,
                       "a valid null is a cached answer, not a failed launch")
    }

    func testMalformedOutputIsNotCachedAsANull() throws {
        let folder = root.appendingPathComponent("malformed")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try Data("MZ".utf8).write(to: folder.appendingPathComponent("app.exe"))
        let log = root.appendingPathComponent("malformed-launches")
        let tool = try fakeTool("not json", loggingTo: log)
        let previous = ProcessInfo.processInfo.environment["ELVORA_XBOX"]
        setenv("ELVORA_XBOX", tool.path, 1)
        defer {
            if let previous { setenv("ELVORA_XBOX", previous, 1) } else { unsetenv("ELVORA_XBOX") }
        }

        XCTAssertNil(XboxReader.title(in: folder))
        XCTAssertNil(XboxReader.title(in: folder))
        XCTAssertEqual(try String(contentsOf: log, encoding: .utf8).count, 2,
                       "a malformed answer is retried, because it is not a valid no-title result")
    }

    func testLibraryListsAnXboxTitleWithoutAnEboot() throws {
        let folder = root.appendingPathComponent("GTA6")
        _ = try write(PEImage(imports: ["xgameruntime.dll"]), named: "game_scarlett_master.exe", in: folder)

        let game = try XCTUnwrap(GameLibrary.inspect(folder))
        XCTAssertEqual(game.executable, .xbox)
        XCTAssertEqual(game.name, "GTA VI")
        XCTAssertEqual(game.titleID, game.xbox?.identifier)
        XCTAssertEqual(game.xbox?.entryRVA, 0x1000)
        XCTAssertEqual(game.version, "")
        // The scan finds it in the library and leaves it out of the "still copying" list.
        let survey = GameLibrary.survey(root)
        XCTAssertEqual(survey.games.map(\.name), ["GTA VI"])
        XCTAssertTrue(survey.incomplete.isEmpty)
    }

    func testAFolderWithAnEbootIsNotTakenForAnXboxTitle() throws {
        let folder = root.appendingPathComponent("ps5")
        try FileManager.default.createDirectory(at: folder.appendingPathComponent("sce_sys"), withIntermediateDirectories: true)
        _ = try write(PEImage(), named: "eboot.bin", in: folder)
        _ = try write(PEImage(), named: "game_scarlett_master.exe", in: folder)
        let game = GameLibrary.inspect(folder)
        XCTAssertNotEqual(game?.executable, .xbox)
    }
}
