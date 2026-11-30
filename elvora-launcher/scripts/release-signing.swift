#!/usr/bin/env swift
import CryptoKit
import Foundation
import Security

// The release signing key: an Ed25519 key whose public half is built into the launcher
// (Sources/ElvoraCore/ReleaseKeys.swift). SHA256SUMS is signed with it, and
// SHA256SUMS.sig goes into the GitHub release beside SHA256SUMS and Elvora-macOS.zip.
//
//     scripts/release-signing.swift generate release-2026-11   (writes .release/release-signing.key, prints the public line)
//     scripts/release-signing.swift public                     (prints the public line again)
//     scripts/release-signing.swift sign <SHA256SUMS>          (prints SHA256SUMS.sig)
//     scripts/release-signing.swift verify <SHA256SUMS> <SHA256SUMS.sig> <release-signing.pub>
//     scripts/release-signing.swift backup <name>              (a second copy in the login Keychain)
//
// The key path is ELVORA_RELEASE_KEY (or the old CONCORDIA_RELEASE_KEY) when set, otherwise
// elvora-launcher/.release/release-signing.key. The key is 32 raw bytes, mode 0600,
// and never goes into git.

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(2)
}

func hex(_ digest: SHA256.Digest) -> String { digest.map { String(format: "%02x", $0) }.joined() }
func publicLine(_ raw: Data, name: String) -> String { "ed25519 \(raw.base64EncodedString()) \(name)" }
func keyID(_ raw: Data) -> String { String(hex(SHA256.hash(data: raw)).prefix(16)) }

let usage = """
usage: release-signing.swift generate <name> [key path]
       release-signing.swift public [name] [key path]
       release-signing.swift sign <SHA256SUMS> [key path]
       release-signing.swift verify <SHA256SUMS> <SHA256SUMS.sig> <public key file>
       release-signing.swift backup <name> [key path]
"""
let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()

func keyURL(_ argument: String?) -> URL {
    if let argument { return URL(fileURLWithPath: argument) }
    if let path = ProcessInfo.processInfo.environment["ELVORA_RELEASE_KEY"] ?? ProcessInfo.processInfo.environment["CONCORDIA_RELEASE_KEY"], !path.isEmpty { return URL(fileURLWithPath: path) }
    return root.appendingPathComponent(".release/release-signing.key")
}

func readKey(_ path: URL) -> Curve25519.Signing.PrivateKey {
    guard let data = try? Data(contentsOf: path), data.count == 32, let key = try? Curve25519.Signing.PrivateKey(rawRepresentation: data) else {
        fail("no 32-byte release key at \(path.path); run generate first")
    }
    return key
}

var arguments = Array(CommandLine.arguments.dropFirst())
guard let command = arguments.first else { fail(usage) }
arguments.removeFirst()

switch command {
case "generate":
    guard let name = arguments.first, !name.isEmpty else { fail(usage) }
    let path = keyURL(arguments.count > 1 ? arguments[1] : nil)
    guard !FileManager.default.fileExists(atPath: path.path) else { fail("\(path.path) already exists; move it away first") }
    let key = Curve25519.Signing.PrivateKey()
    do {
        try FileManager.default.createDirectory(at: path.deletingLastPathComponent(), withIntermediateDirectories: true,
                                                attributes: [.posixPermissions: 0o700])
        try key.rawRepresentation.write(to: path, options: [.atomic])
        try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: path.path)
    } catch {
        fail("cannot write \(path.path): \(error.localizedDescription)")
    }
    print(publicLine(key.publicKey.rawRepresentation, name: name))

case "public":
    let name = arguments.first ?? "release"
    let path = keyURL(arguments.count > 1 ? arguments[1] : nil)
    print(publicLine(readKey(path).publicKey.rawRepresentation, name: name))

case "sign":
    guard let path = arguments.first else { fail(usage) }
    guard let sums = try? Data(contentsOf: URL(fileURLWithPath: path)) else { fail("cannot read \(path)") }
    let key = readKey(keyURL(arguments.count > 1 ? arguments[1] : nil))
    guard let signature = try? key.signature(for: sums) else { fail("cannot sign \(path)") }
    print("ed25519 \(keyID(key.publicKey.rawRepresentation)) \(signature.base64EncodedString())")

case "verify":
    guard arguments.count == 3 else { fail(usage) }
    guard let sums = try? Data(contentsOf: URL(fileURLWithPath: arguments[0])),
          let signatures = try? String(contentsOfFile: arguments[1], encoding: .utf8),
          let publicKeys = try? String(contentsOfFile: arguments[2], encoding: .utf8) else { fail("cannot read the sums, signature or public key") }
    var ids: [String] = []
    for line in publicKeys.split(whereSeparator: \.isNewline) {
        let fields = line.split(separator: " ")
        guard fields.count == 3, fields[0] == "ed25519",
              let raw = Data(base64Encoded: String(fields[1])), raw.count == 32,
              let key = try? Curve25519.Signing.PublicKey(rawRepresentation: raw) else { continue }
        ids.append(keyID(raw))
        for entry in signatures.split(whereSeparator: \.isNewline) {
            let parts = entry.split(separator: " ")
            guard parts.count == 3, parts[0] == "ed25519", String(parts[1]) == keyID(raw),
                  let signature = Data(base64Encoded: String(parts[2])), signature.count == 64 else { continue }
            if key.isValidSignature(signature, for: sums) {
                print("OK \(fields[2]) \(keyID(raw)) over \(sums.count) bytes of \(arguments[0])")
                exit(0)
            }
        }
    }
    fail(ids.isEmpty ? "no Ed25519 public key in \(arguments[2])"
                     : "SHA256SUMS.sig has no signature by \(ids.joined(separator: ", ")) that matches SHA256SUMS")

case "backup":
    guard let name = arguments.first else { fail(usage) }
    let key = readKey(keyURL(arguments.count > 1 ? arguments[1] : nil))
    let service = "Elvora release signing key"
    // Base64 text, so `security find-generic-password -w` restores it. The key itself never
    // appears on a command line.
    let value = Data(key.rawRepresentation.base64EncodedString().utf8)
    let query: [String: Any] = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: service,
        kSecAttrAccount as String: name,
    ]
    var status = SecItemUpdate(query as CFDictionary, [kSecValueData as String: value] as CFDictionary)
    if status == errSecItemNotFound {
        var item = query
        item[kSecValueData as String] = value
        status = SecItemAdd(item as CFDictionary, nil)
    }
    guard status == errSecSuccess else { fail("Keychain error \(status)") }
    print("backed up \(name) to the login Keychain (service: \(service))")

default:
    fail(usage)
}
