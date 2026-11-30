import Foundation

/// An Xbox Series (GDK) title image as found inside a games folder: a PE32+ executable with a
/// preferred base, an entry point and section protections. Recognition only — nothing here maps,
/// relocates or runs the image; the engine's mapper does that from the command line.
///
/// Every read is bounded by the file's own length, so a truncated or hostile file is `nil`
/// instead of a crash or an unbounded allocation.
public struct XboxImage: Sendable, Hashable {
    public struct Section: Sendable, Hashable {
        public let name: String
        public let virtualAddress: UInt32
        public let virtualSize: UInt32
        public let rawPointer: UInt32
        public let rawSize: UInt32
        public let characteristics: UInt32

        public var isExecutable: Bool { characteristics & 0x2000_0000 != 0 }
        public var isWritable: Bool { characteristics & 0x8000_0000 != 0 }
        public var isReadable: Bool { characteristics & 0x4000_0000 != 0 }

        /// The guest protection the section asks for, in the engine's vocabulary.
        public var protection: String {
            if isExecutable { return "RX" }
            return isWritable ? "RW" : "R"
        }
    }

    public let path: URL
    public let machine: UInt16
    public let imageBase: UInt64
    public let entryRVA: UInt32
    public let imageSize: UInt32
    public let sizeOfHeaders: UInt32
    public let subsystem: UInt16
    public let sections: [Section]
    /// Module names the image imports, lowercased, in table order.
    public let modules: [String]

    public var isX86_64: Bool { machine == 0x8664 }
    public var entryAddress: UInt64 { imageBase &+ UInt64(entryRVA) }

    /// `GTA VI` for the known title, else the file's own name.
    public var titleName: String {
        XboxDetect.knownTitles[path.lastPathComponent.lowercased()] ?? path.deletingPathExtension().lastPathComponent
    }

    /// A stable identifier for the image itself, so the same dump in two folders is one game.
    public var identifier: String {
        var hash: UInt64 = 0xcbf2_9ce4_8422_2325
        for value in [imageBase, UInt64(entryRVA), UInt64(imageSize)] {
            for shift in stride(from: 0, to: 64, by: 8) {
                hash = (hash ^ ((value >> UInt64(shift)) & 0xff)) &* 0x0000_0100_0000_01b3
            }
        }
        return String(format: "XBX%05X", UInt32(truncatingIfNeeded: hash) & 0xF_FFFF)
    }

    public func section(containing rva: UInt32) -> Section? {
        sections.first { rva >= $0.virtualAddress && rva &- $0.virtualAddress < max($0.virtualSize, 1) }
    }

    /// One line per fact the launcher and the engine both need: base, entry, protections.
    public var summary: String {
        let regions = sections.prefix(6).map { "\($0.name) \($0.protection)" }.joined(separator: ", ")
        let more = sections.count > 6 ? ", +\(sections.count - 6) more" : ""
        return String(format: "base 0x%llx, entry 0x%llx, image 0x%x, %d section(s): %@%@",
                      imageBase, entryAddress, imageSize, sections.count, regions, more)
    }
}

/// Finds and identifies Xbox Series title images. Read-only: no mapping, no execution.
public enum XboxDetect {
    /// The known GTA VI Xbox Series title executable, and the name to show for it.
    public static let knownTitles: [String: String] = ["game_scarlett_master.exe": "GTA VI"]

    /// The modules that make a PE an Xbox GDK build rather than a Windows program.
    static let gdkModules: Set<String> = [
        "xgameruntime.dll", "xmem.dll", "d3d12_xs.dll", "d3d12.dll", "d3d12core.dll",
        "xgamepad.dll", "xaudio2_9.dll", "xgameruntime",
    ]

    static let maxSections = 96
    static let maxImports = 128

    /// The image at `url`, or nil when it is not an x86-64 PE32+.
    public static func image(at url: URL) -> XboxImage? {
        guard let bytes = PEBytes(url) else { return nil }
        return parse(bytes, url: url)
    }

    /// The Xbox title in `folder`: a known title by name, else a PE32+ that imports the GDK.
    ///
    /// The name check comes first because a retail dump's title is unambiguous, and an import
    /// scan costs a few bounded reads of `.idata`.
    public static func title(in folder: URL) -> XboxImage? {
        let manager = FileManager.default
        guard let entries = try? manager.contentsOfDirectory(at: folder, includingPropertiesForKeys: [.isRegularFileKey], options: [.skipsHiddenFiles]) else { return nil }
        let executables = entries
            .filter { $0.pathExtension.lowercased() == "exe" }
            .sorted { $0.lastPathComponent.localizedStandardCompare($1.lastPathComponent) == .orderedAscending }
        guard !executables.isEmpty else { return nil }
        for url in executables where knownTitles[url.lastPathComponent.lowercased()] != nil {
            if let image = image(at: url) { return image }
        }
        for url in executables {
            guard let image = image(at: url), image.modules.contains(where: { gdkModules.contains($0) }) else { continue }
            return image
        }
        return nil
    }

    /// Whether the image imports anything from the GDK.
    public static func isGdkBuild(_ image: XboxImage) -> Bool {
        image.modules.contains { gdkModules.contains($0) }
    }

    static func parse(_ bytes: PEBytes, url: URL) -> XboxImage? {
        guard bytes.bytes(0, 2) == [0x4D, 0x5A] else { return nil } // "MZ"
        guard let peOffset = bytes.u32(0x3C), peOffset >= 0x40, peOffset <= 0x10_000 else { return nil }
        let pe = UInt64(peOffset)
        guard bytes.u32(pe) == 0x0000_4550 else { return nil } // "PE\0\0"
        guard let machine = bytes.u16(pe + 4), machine == 0x8664 else { return nil }
        guard let sectionCount = bytes.u16(pe + 6), sectionCount > 0, Int(sectionCount) <= maxSections else { return nil }
        guard let optionalSize = bytes.u16(pe + 20), optionalSize >= 112, optionalSize <= 0x0FFF else { return nil }
        let optional = pe + 24
        guard bytes.u16(optional) == 0x20B else { return nil } // PE32+
        guard let imageBase = bytes.u64(optional + 24),
              let entryRVA = bytes.u32(optional + 16),
              let imageSize = bytes.u32(optional + 56),
              let sizeOfHeaders = bytes.u32(optional + 60),
              let subsystem = bytes.u16(optional + 68) else { return nil }

        let table = optional + UInt64(optionalSize)
        var sections: [XboxImage.Section] = []
        sections.reserveCapacity(Int(sectionCount))
        for index in 0..<Int(sectionCount) {
            let at = table + UInt64(index) * 40
            guard let name = bytes.cString(at, max: 8),
                  let virtualSize = bytes.u32(at + 8),
                  let virtualAddress = bytes.u32(at + 12),
                  let rawSize = bytes.u32(at + 16),
                  let rawPointer = bytes.u32(at + 20),
                  let characteristics = bytes.u32(at + 36) else { return nil }
            sections.append(.init(name: name, virtualAddress: virtualAddress, virtualSize: virtualSize,
                                  rawPointer: rawPointer, rawSize: rawSize, characteristics: characteristics))
        }

        let modules = imports(bytes, optional: optional, sections: sections)
        return XboxImage(path: url, machine: machine, imageBase: imageBase, entryRVA: entryRVA,
                         imageSize: imageSize, sizeOfHeaders: sizeOfHeaders, subsystem: subsystem,
                         sections: sections, modules: modules)
    }

    static func imports(_ bytes: PEBytes, optional: UInt64, sections: [XboxImage.Section]) -> [String] {
        guard let directoryCount = bytes.u32(optional + 108), directoryCount > 1 else { return [] }
        let directory = optional + 112 + 8
        guard let rva = bytes.u32(directory), rva != 0 else { return [] }
        var modules: [String] = []
        for index in 0..<maxImports {
            let descriptorRVA = UInt64(rva) + UInt64(index) * 20
            guard descriptorRVA <= UInt64(UInt32.max), let descriptor = fileOffset(ofRVA: UInt32(descriptorRVA), sections: sections) else { break }
            guard let nameRVA = bytes.u32(descriptor + 12), nameRVA != 0 else { break }
            guard let nameAt = fileOffset(ofRVA: nameRVA, sections: sections), let name = bytes.cString(nameAt, max: 128) else { break }
            modules.append(name.lowercased())
        }
        return modules
    }

    static func fileOffset(ofRVA rva: UInt32, sections: [XboxImage.Section]) -> UInt64? {
        for section in sections where rva >= section.virtualAddress && rva &- section.virtualAddress < section.rawSize {
            return UInt64(section.rawPointer) + UInt64(rva &- section.virtualAddress)
        }
        return nil
    }
}

/// A bounded reader over a file: every access checks the file's length first.
struct PEBytes {
    private let handle: FileHandle
    let size: UInt64

    init?(_ url: URL) {
        guard let handle = try? FileHandle(forReadingFrom: url) else { return nil }
        guard let size = try? handle.seekToEnd(), size >= 0x40 else {
            try? handle.close()
            return nil
        }
        self.handle = handle
        self.size = size
    }

    func bytes(_ offset: UInt64, _ count: Int) -> [UInt8]? {
        guard count >= 0, offset <= size, UInt64(count) <= size &- offset else { return nil }
        guard (try? handle.seek(toOffset: offset)) != nil,
              let data = try? handle.read(upToCount: count), data.count == count else { return nil }
        return [UInt8](data)
    }

    func u16(_ offset: UInt64) -> UInt16? {
        bytes(offset, 2).map { UInt16($0[0]) | UInt16($0[1]) << 8 }
    }

    func u32(_ offset: UInt64) -> UInt32? {
        bytes(offset, 4).map { UInt32($0[0]) | UInt32($0[1]) << 8 | UInt32($0[2]) << 16 | UInt32($0[3]) << 24 }
    }

    func u64(_ offset: UInt64) -> UInt64? {
        bytes(offset, 8).map { value in
            (0..<8).reduce(UInt64(0)) { $0 | UInt64(value[$1]) << UInt64($1 * 8) }
        }
    }

    /// A NUL-terminated string of at most `max` bytes; nil when it is empty or unterminated.
    func cString(_ offset: UInt64, max: Int) -> String? {
        guard let raw = bytes(offset, max) else { return nil }
        guard let end = raw.firstIndex(of: 0) else { return nil }
        guard end > 0 else { return nil }
        return String(decoding: raw[..<end], as: UTF8.self)
    }
}
