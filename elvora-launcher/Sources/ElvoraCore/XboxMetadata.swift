import Foundation

/// One Xbox Series title image as the Rust `xbox-compat --json` tool describes it: the stable
/// identifier, the title name and the PE fields the identifier is made from. Recognition only;
/// nothing here maps, relocates or runs the image.
public struct XboxImage: Sendable, Hashable, Decodable {
    public let identifier: String
    public let titleName: String
    public let executable: String
    public let path: URL
    public let imageBase: UInt64
    public let entryRVA: UInt32
    public let imageSize: UInt32
    /// Module names the image imports, lowercased, in table order.
    public let modules: [String]

    /// Every title the reader returns is an x86-64 PE32+ image.
    public var isX86_64: Bool { true }
    public var entryAddress: UInt64 { imageBase &+ UInt64(entryRVA) }

    private enum CodingKeys: String, CodingKey {
        case identifier
        case titleName
        case executable
        case path
        case imageBase
        case entryRva
        case imageSize
        case modules
    }

    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        identifier = try values.decode(String.self, forKey: .identifier)
        titleName = try values.decode(String.self, forKey: .titleName)
        executable = try values.decode(String.self, forKey: .executable)
        let pathText = try values.decode(String.self, forKey: .path)
        path = URL(fileURLWithPath: pathText)
        imageBase = try values.decode(UInt64.self, forKey: .imageBase)
        entryRVA = try values.decode(UInt32.self, forKey: .entryRva)
        imageSize = try values.decode(UInt32.self, forKey: .imageSize)
        modules = try values.decode([String].self, forKey: .modules)
        guard Self.isIdentifier(identifier) else {
            throw DecodingError.dataCorruptedError(forKey: .identifier, in: values,
                                                   debugDescription: "the Xbox identifier is not XBX followed by five uppercase hex digits")
        }
        guard !titleName.isEmpty else {
            throw DecodingError.dataCorruptedError(forKey: .titleName, in: values,
                                                   debugDescription: "the Xbox title name is empty")
        }
    }

    /// The existing title ID format: `XBX` and exactly five uppercase hex digits.
    private static func isIdentifier(_ text: String) -> Bool {
        let bytes = Array(text.utf8)
        guard bytes.count == 8, bytes.starts(with: Array("XBX".utf8)) else { return false }
        return bytes.dropFirst(3).allSatisfy { byte in
            (0x30...0x39).contains(byte) || (0x41...0x46).contains(byte)
        }
    }
}

/// Finds an Xbox Series title in a game folder through the bundled `xbox-compat --json` tool.
/// The tool runs once per unchanged folder listing; a valid `null` (a Windows-only or ordinary
/// PE folder) is cached too, so a library scan does not launch it again and again.
public enum XboxReader {
    private struct Cached {
        let stamp: String
        let image: XboxImage?
    }

    private static let lock = NSLock()
    private static var cache: [String: Cached] = [:]

    /// The Xbox title in `folder`, or nil when it has no Xbox Series image or the tool cannot
    /// answer. The caller reads a library on a background queue; a folder with no `.exe` never
    /// launches the process.
    public static func title(in folder: URL) -> XboxImage? {
        let manager = FileManager.default
        guard let entries = try? manager.contentsOfDirectory(at: folder,
                                                             includingPropertiesForKeys: [.isRegularFileKey, .fileSizeKey, .contentModificationDateKey],
                                                             options: [.skipsHiddenFiles]) else { return nil }
        let executables = entries
            .filter { url in
                guard url.pathExtension.lowercased() == "exe" else { return false }
                return (try? url.resourceValues(forKeys: [.isRegularFileKey]))?.isRegularFile == true
            }
            .sorted { $0.lastPathComponent.localizedStandardCompare($1.lastPathComponent) == .orderedAscending }
        guard !executables.isEmpty else { return nil }
        let key = folder.standardizedFileURL.path
        let stamp = executables.map { url -> String in
            let values = try? url.resourceValues(forKeys: [.fileSizeKey, .contentModificationDateKey])
            let date = values?.contentModificationDate?.timeIntervalSince1970 ?? 0
            return "\(url.lastPathComponent):\(values?.fileSize ?? 0):\(date)"
        }.joined(separator: "|")
        lock.lock()
        let cached = cache[key]
        lock.unlock()
        if let cached, cached.stamp == stamp { return cached.image }

        guard XboxPreflight.locate() != nil else { return nil }
        let image: XboxImage?
        do {
            image = try decode(try XboxPreflight.metadata(for: folder))
        } catch {
            return nil
        }
        lock.lock()
        cache[key] = Cached(stamp: stamp, image: image)
        lock.unlock()
        return image
    }

    /// The metadata for one executable, for tests and callers that already have a file.
    public static func at(_ url: URL) -> XboxImage? {
        guard XboxPreflight.locate() != nil else { return nil }
        do {
            return try decode(try XboxPreflight.metadata(for: url))
        } catch {
            return nil
        }
    }

    /// Decodes an object, or `null` when the tool found no Xbox title. Missing or malformed
    /// fields throw rather than becoming a guessed title.
    static func decode(_ data: Data) throws -> XboxImage? {
        try JSONDecoder().decode(XboxImage?.self, from: data)
    }
}
