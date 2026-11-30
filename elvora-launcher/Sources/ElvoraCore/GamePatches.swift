import Foundation

/// Per-title byte patches for an executable relinked with `relinker --macos`: the Swift form of
/// tools/macos/game_patches.py, reading the same tools/macos/patches/<title id>.json files. The
/// file's shape and its resolution choices are read here; the Mach-O offsets, the edits and the
/// output resolution are written by the Rust conversion backend (`rust/core/src/macho.rs`).
public struct GamePatches: Decodable {
    public struct Edit: Decodable {
        let address: String
        let original: String
        let replacement: String
    }

    public struct Patch: Decodable {
        public let name: String
        let edits: [Edit]
    }

    public struct Field: Decodable {
        let value: String
        let address: String
        let instruction: String
        let offset: Int
    }

    public struct Resolution: Decodable {
        public let `default`: String
        public let choices: [String]
        let fields: [Field]
    }

    public let patches: [Patch]
    public let resolution: Resolution?
    /// The file the patches were read from: the backend applies them from it.
    public var source: URL?

    enum CodingKeys: String, CodingKey {
        case patches
        case resolution
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        patches = try container.decodeIfPresent([Patch].self, forKey: .patches) ?? []
        resolution = try container.decodeIfPresent(Resolution.self, forKey: .resolution)
        source = nil
    }

    public static func load(titleID: String, from directory: URL) -> GamePatches? {
        let file = directory.appendingPathComponent(titleID + ".json")
        guard let data = try? Data(contentsOf: file),
              var patches = try? JSONDecoder().decode(GamePatches.self, from: data) else { return nil }
        patches.source = file
        return patches
    }

    /// Applies the patches to the executable; returns (name, state) pairs as game_patches.py does.
    public func apply(to eboot: URL) throws -> [(String, String)] {
        guard !patches.isEmpty else { return [] }
        guard let source else { throw RustBackend.Failure("the patches have no file to apply from") }
        return try RustBackend.applyPatches(source, to: eboot)
    }

    /// The file offsets of the width and height values, or nil when this build does not match.
    public func resolutionOffsets(in eboot: URL) -> (width: Int, height: Int)? {
        guard let source else { return nil }
        return try? RustBackend.resolutionOffsets(source, in: eboot)
    }

    public static func parse(resolution text: String) -> (UInt32, UInt32)? {
        let parts = text.lowercased().split(separator: "x")
        guard parts.count == 2, let width = UInt32(parts[0]), let height = UInt32(parts[1]), width > 0, height > 0 else { return nil }
        return (width, height)
    }

    /// Writes an output resolution into the executable's width and height values.
    public func write(resolution text: String, to eboot: URL) throws {
        guard let source else { throw RustBackend.Failure("the patches have no file to apply from") }
        try RustBackend.writeResolution(text, patches: source, to: eboot)
    }
}
