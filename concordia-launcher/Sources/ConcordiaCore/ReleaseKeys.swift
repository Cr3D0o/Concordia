// The public half of the release signing key, kept identical to release/release-signing.pub.
// The private half is .release/release-signing.key, never committed; see release/README.md.

/// The Ed25519 public keys Concordia releases are signed with, "ed25519 <base64> <name>" a line.
enum ReleaseKeys {
    static let list = """
    ed25519 3+cvXfkPzLI8DPFTBbplwHZMA+RNXUoBJ4Saxyl45bs= release-2026-11
    """
}
