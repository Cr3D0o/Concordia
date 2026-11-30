// Written by tools/release/embed_keys.sh from tools/release/release-signing.pub: change that
// file and run the script rather than editing this one.

/// The Ed25519 public keys Concordia releases are signed with, "ed25519 <base64> <name>" a line
/// (docs/dev/SIGNED_UPDATES.md in Concordia-ARM).
enum ReleaseKeys {
    static let list = """
    ed25519 3+cvXfkPzLI8DPFTBbplwHZMA+RNXUoBJ4Saxyl45bs= release-2026-11
    """
}
