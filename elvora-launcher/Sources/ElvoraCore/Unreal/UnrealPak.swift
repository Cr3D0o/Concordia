import Foundation

/// Reads files out of an Unreal Engine .pak through the Rust backend: `pak-list` returns the
/// archive's version and paths, and `pak-read` returns one entry's extracted bytes. The codec
/// lives in `rust/codecs`; this type only keeps the API the launcher and UnrealControls use.
///
/// The backend supports pak versions 3 to 11, the old index and the 4.26+ encoded directory
/// index, and stored or zlib-compressed entries. An encrypted index, encrypted files and other
/// compression methods are refused with a useful error.
public struct UnrealPak {
    public static let magic: UInt32 = 0x5A6F_12E1

    public struct Failure: Error, CustomStringConvertible {
        public let description: String
        public init(_ description: String) { self.description = description }
    }

    private struct Listing: Decodable {
        let version: Int
        let paths: [String]
    }

    public let url: URL
    public let version: Int
    /// The paths of the files in the pak, mount point included.
    public let paths: [String]

    public init(url: URL) throws {
        self.url = url
        let data: Data
        do {
            data = try RustBackend.pakList(url)
        } catch {
            throw Self.failure(error)
        }
        guard let listing = try? JSONDecoder().decode(Listing.self, from: data) else {
            throw Failure("the pak reader said nothing it could read")
        }
        self.version = listing.version
        self.paths = listing.paths
    }

    /// The file whose path ends with `suffix` (no matter the case), nil when there is none or it
    /// cannot be read.
    public func file(endingWith suffix: String) -> Data? {
        let lower = suffix.lowercased()
        guard let path = paths.filter({ $0.lowercased().hasSuffix(lower) }).min(by: { $0.count < $1.count }) else { return nil }
        return try? file(path)
    }

    public func file(_ path: String) throws -> Data {
        do {
            return try RustBackend.pakRead(url, path: path)
        } catch {
            throw Self.failure(error)
        }
    }

    private static func failure(_ error: Error) -> Failure {
        if let failure = error as? RustBackend.Failure { return Failure(failure.message) }
        return Failure(error.localizedDescription)
    }
}
