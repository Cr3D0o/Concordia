import Foundation

/// Why a .ffpfsc is not unpacked though it reads as one: the two the launcher can say for sure,
/// unlike a file that is damaged or still being copied.
public enum ArchiveProblem: String, Sendable, Equatable {
    /// Its PFSC blocks are compressed. ConcordiaDevKit's packager never writes those, other tools do.
    case compressed
    /// A layout the launcher does not read: signed, encrypted, 64-bit inodes, or any other than
    /// the one ConcordiaDevKit's FfpfscPackager writes.
    case unsupported
}

/// A game in one file, as ConcordiaDevKit's FfpfscPackager writes it. The byte-level reading and
/// unpacking live in the Rust conversion backend (`rust/core/src/pfs.rs`); what stays here is how
/// a file is recognised and the bound the panel puts on an icon before decoding it.
enum Ffpfsc {
    /// The largest icon side a .ffpfsc's icon0.png may have to be shown.
    static let maxIconSide: UInt32 = 4096

    static func matches(_ url: URL) -> Bool { url.pathExtension.lowercased() == "ffpfsc" }

    /// PNG signature, and an IHDR no larger than `maxIconSide` a side: the picture is decoded for
    /// the panel, and a very large one (or a decompression bomb) is simply not shown.
    static func isReasonablePNG(_ bytes: [UInt8]) -> Bool {
        let signature: [UInt8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]
        guard bytes.count >= 24, Array(bytes[0..<8]) == signature, Array(bytes[12..<16]) == Array("IHDR".utf8) else { return false }
        func big(_ at: Int) -> UInt32 { UInt32(bytes[at]) << 24 | UInt32(bytes[at + 1]) << 16 | UInt32(bytes[at + 2]) << 8 | UInt32(bytes[at + 3]) }
        return big(16) <= maxIconSide && big(20) <= maxIconSide
    }
}
