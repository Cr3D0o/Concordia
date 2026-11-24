import Foundation
import Security

/// Where secrets are kept, one item per account name.
public protocol SecretVault: AnyObject, Sendable {
    func read(_ account: String) -> Data?
    /// Keeps `data` for `account`, nil forgets it; false when the vault refused.
    @discardableResult
    func write(_ data: Data?, for account: String) -> Bool
}

/// Kept for this run only (tests, previews).
public final class MemoryVault: SecretVault, @unchecked Sendable {
    private var items: [String: Data] = [:]
    private let lock = NSLock()
    /// Every write fails (a test of a vault that says no).
    public var refuses = false

    public init() {}

    public func read(_ account: String) -> Data? { lock.withLock { items[account] } }

    public func write(_ data: Data?, for account: String) -> Bool {
        lock.withLock {
            guard !refuses else { return false }
            items[account] = data
            return true
        }
    }
}

/// Generic passwords in the Keychain, one per account. The launcher no longer keeps its secrets
/// here (FileVault does): this moves over the items an earlier build left behind (KeychainMove),
/// and keeps the tests' own keychain files.
///
/// macOS checks each item's partition list, which names an ad hoc build by its cdhash: a build the
/// list does not name waits on macOS's password prompt for the first read. The launcher is signed
/// ad hoc, so every update is another such build, and that prompt is why the secrets are a file
/// now.
public final class KeychainVault: SecretVault, @unchecked Sendable {
    public let service: String
    /// A keychain file of its own (tests); nil is the user's default keychain.
    private let keychain: SecKeychain?
    /// Items made for this Mac only: readable after the first unlock, never synchronised to iCloud
    /// Keychain nor moved to another Mac (end-to-end encryption's device keys).
    public let thisDeviceOnly: Bool
    /// Reads only what this build may have without macOS asking, and never prompts: an item it
    /// may not read is absent (KeychainMove, which must not interrupt the start).
    public let silent: Bool
    /// What this run read, by account (nil inside: no such item). A write forgets its account, so
    /// the read after it comes from the Keychain and shows what the Keychain really kept.
    private var known: [String: Data?] = [:]
    private let lock = NSLock()

    public init(service: String = "Concordia Concordia", keychain: SecKeychain? = nil, thisDeviceOnly: Bool = false, silent: Bool = false) {
        self.service = service
        self.keychain = keychain
        self.thisDeviceOnly = thisDeviceOnly
        self.silent = silent
    }

    private func query(_ account: String) -> [String: Any] {
        var query: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service, kSecAttrAccount as String: account]
        if let keychain { query[kSecMatchSearchList as String] = [keychain] }
        return query
    }

    public func read(_ account: String) -> Data? {
        if let kept = lock.withLock({ known[account] }) { return kept }
        var query = query(account)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        let data: Data?
        let status = silent ? Self.askingNothing({ SecItemCopyMatching(query as CFDictionary, &result) }) : SecItemCopyMatching(query as CFDictionary, &result)
        switch status {
        case errSecSuccess: data = result as? Data
        case errSecItemNotFound: data = nil
        // Refused or cancelled at the prompt: asked again next time.
        default: return nil
        }
        lock.withLock { _ = known.updateValue(data, forKey: account) }
        return data
    }

    public func write(_ data: Data?, for account: String) -> Bool {
        defer { lock.withLock { _ = known.removeValue(forKey: account) } }
        guard let data else {
            let status = SecItemDelete(query(account) as CFDictionary)
            return status == errSecSuccess || status == errSecItemNotFound
        }
        let status = SecItemUpdate(query(account) as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        if status == errSecSuccess { return true }
        guard status == errSecItemNotFound else { return false }
        var item: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service, kSecAttrAccount as String: account,
                                   kSecAttrLabel as String: service, kSecValueData as String: data]
        if let keychain { item[kSecUseKeychain as String] = keychain }
        if let access = Self.anyAppReads(label: service) { item[kSecAttrAccess as String] = access }
        if thisDeviceOnly {
            item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            item[kSecAttrSynchronizable as String] = false
        }
        return SecItemAdd(item as CFDictionary, nil) == errSecSuccess
    }

    /// macOS's password prompt is the process's setting, so one read has it off at a time.
    private static let asking = NSLock()

    /// `body` with macOS's password prompt off: an item this build may not read answers
    /// errSecInteractionNotAllowed instead of asking for the Mac's password.
    static func askingNothing(_ body: () -> OSStatus) -> OSStatus {
        asking.withLock {
            SecKeychainSetUserInteractionAllowed(false)
            defer { SecKeychainSetUserInteractionAllowed(true) }
            return body()
        }
    }

    /// An access whose decrypt rule names no app: any app of this user reads the item without a
    /// prompt (changing the rules themselves still asks).
    private static func anyAppReads(label: String) -> SecAccess? {
        var access: SecAccess?
        guard SecAccessCreate(label as CFString, [] as CFArray, &access) == errSecSuccess, let access else { return nil }
        var list: CFArray?
        guard SecAccessCopyACLList(access, &list) == errSecSuccess, let acls = list as? [SecACL] else { return nil }
        for acl in acls {
            let authorizations = SecACLCopyAuthorizations(acl) as? [String] ?? []
            guard authorizations.contains(kSecACLAuthorizationDecrypt as String) else { continue }
            var applications: CFArray?
            var description: CFString?
            var prompt = SecKeychainPromptSelector()
            guard SecACLCopyContents(acl, &applications, &description, &prompt) == errSecSuccess else { return nil }
            guard SecACLSetContents(acl, nil, description ?? (label as CFString), prompt) == errSecSuccess else { return nil }
        }
        return access
    }
}

/// Secrets in a file only this user can read (0600), in a folder only this user can open (0700):
/// the profiles' sessions and this Mac's end-to-end encryption keys.
///
/// The launcher is signed ad hoc, so the Keychain treats every update as another app and asks for
/// the Mac's password before the first read of an item. A file of this user's never asks. What an
/// earlier build kept in the Keychain is moved over once, without prompting (KeychainMove).
public final class FileVault: SecretVault, @unchecked Sendable {
    /// .../Library/Application Support/Concordia/Secrets
    public static var folder: URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("Concordia/Secrets", isDirectory: true)
    }

    /// Where the profiles' sessions are kept.
    public static var defaultFile: URL { folder.appendingPathComponent("sessions.json") }

    /// Where this Mac's end-to-end encryption keys are kept, apart from the sessions.
    public static var e2eeFile: URL { folder.appendingPathComponent("e2ee.json") }

    public let file: URL
    private let lock = NSLock()

    public init(file: URL = FileVault.defaultFile) {
        self.file = file
    }

    /// What is kept: each account and its bytes in base64.
    private func all() -> [String: String] {
        (try? Data(contentsOf: file)).flatMap { try? JSONDecoder().decode([String: String].self, from: $0) } ?? [:]
    }

    public func read(_ account: String) -> Data? {
        lock.withLock { all()[account].flatMap { Data(base64Encoded: $0) } }
    }

    @discardableResult
    public func write(_ data: Data?, for account: String) -> Bool {
        lock.withLock {
            var items = all()
            items[account] = data?.base64EncodedString()
            do {
                try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
                try JSONEncoder().encode(items).write(to: file, options: .atomic)
                try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: file.path)
                return true
            } catch {
                return false
            }
        }
    }

    /// Makes the file, empty, when it is not there: the Keychain move happened, so it is not
    /// done again.
    public func ensureFile() {
        lock.withLock {
            guard !FileManager.default.fileExists(atPath: file.path) else { return }
            try? FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
            FileManager.default.createFile(atPath: file.path, contents: Data("{}".utf8), attributes: [.posixPermissions: 0o600])
        }
    }

    /// Every secret kept, for a report to take out wherever one appears.
    public var secrets: [String] {
        lock.withLock { all().values.compactMap { Data(base64Encoded: $0) }.compactMap { String(data: $0, encoding: .utf8) } }
    }
}

/// The secrets an earlier launcher kept in the Keychain, moved into the files FileVault keeps:
/// the profiles' sessions and this Mac's end-to-end encryption keys. An item is read only where
/// macOS lets this build have it without asking, so a build the item's partition list does not
/// name leaves it behind rather than asking for the Mac's password. Done once, marked by the
/// sessions file being there.
public enum KeychainMove {
    /// The Keychain's service of the profiles' sessions.
    public static let sessionsService = "Concordia Concordia"

    public static func moveOnce(into vault: FileVault, keys: FileVault = FileVault(file: FileVault.e2eeFile)) {
        guard !FileManager.default.fileExists(atPath: vault.file.path) else { return }
        copy(service: sessionsService, into: vault)
        copy(service: TogetherE2EEKeys.service, into: keys)
        vault.ensureFile()
        keys.ensureFile()
    }

    /// Every item of `service` this build may read without a prompt, into `vault`.
    public static func copy(service: String, into vault: SecretVault) {
        // The names need no decryption, so listing them never asks; each item's data does, and is
        // read silently (an item this build may not have is left where it is).
        let listing: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service,
                                      kSecReturnAttributes as String: true, kSecMatchLimit as String: kSecMatchLimitAll]
        var result: CFTypeRef?
        guard SecItemCopyMatching(listing as CFDictionary, &result) == errSecSuccess, let items = result as? [[String: Any]] else { return }
        for item in items {
            guard let account = item[kSecAttrAccount as String] as? String,
                  let data = KeychainVault(service: service, silent: true).read(account) else { continue }
            vault.write(data, for: account)
        }
    }
}

/// The Concordia session of each profile, in the vault by profile.
public enum ProfileSessions {
    public static func account(for profile: String) -> String { "session.\(profile)" }

    public static func store(for profile: String, in vault: SecretVault) -> TokenStore {
        TokenStore(vault: vault, account: account(for: profile))
    }

    /// The tokens of every profile, for a crash report to take out wherever they appear.
    public static func secrets(in vault: SecretVault, accounts: [String]) -> [String] {
        accounts.flatMap { TokenStore(vault: vault, account: $0).secrets }
    }
}
