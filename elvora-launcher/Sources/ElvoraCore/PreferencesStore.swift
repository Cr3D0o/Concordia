import Foundation

/// The launcher's preferences, as the app and the command line both see them.
///
/// `AppModel.Preferences` owns the decoded shape in the GUI. The CLI must not grow a second
/// settings model, so it edits the same suite's JSON document by key. That keeps every field the
/// GUI knows, including fields a newer launcher adds, and means a setting written by one interface
/// is read by the other.
public enum ElvoraPreferences {
    public static let bundleIdentifier = "org.elvora.launcher"
    public static let key = "Elvora.preferences.v1"

    /// A notification posted after the CLI changes the document. The GUI listens for it and
    /// reloads, so a setting changed from the terminal appears without restarting Elvora.
    public static let changedNotification = Notification.Name("Elvora.preferences.changed")

    public static var defaults: UserDefaults {
        UserDefaults(suiteName: bundleIdentifier) ?? .standard
    }

    /// The preferences file the suite reads, for backups and diagnostics. It is not parsed
    /// directly: `defaults` is the source of truth and honours cfprefsd's cache.
    public static var file: URL {
        FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Preferences/\(bundleIdentifier).plist")
    }

    public static func data() -> Data? {
        defaults.data(forKey: key)
    }

    public static func dictionary() -> [String: Any]? {
        guard let data = data(), let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return nil }
        return object
    }

    @discardableResult
    public static func save(_ dictionary: [String: Any]) -> Bool {
        guard JSONSerialization.isValidJSONObject(dictionary), let data = try? JSONSerialization.data(withJSONObject: dictionary, options: [.sortedKeys]) else { return false }
        defaults.set(data, forKey: key)
        return true
    }

    /// The folders in the order the library uses. The legacy single-folder key is read through
    /// the same `LibraryFolders` rule as the GUI.
    public static func libraryFolders() -> [String] {
        let object = dictionary() ?? [:]
        return LibraryFolders.list(object["gamesFolders"] as? [String], legacy: object["gamesFolder"] as? String)
    }

    /// Replace the folder list and keep `gamesFolder` in step, exactly as `Preferences` does.
    @discardableResult
    public static func setLibraryFolders(_ folders: [String]) -> Bool {
        var object = dictionary() ?? [:]
        if folders.isEmpty {
            object.removeValue(forKey: "gamesFolders")
            object.removeValue(forKey: "gamesFolder")
        } else {
            object["gamesFolders"] = folders
            object["gamesFolder"] = folders[0]
        }
        guard save(object) else { return false }
        notifyChanged()
        return true
    }

    public static func notifyChanged() {
        DistributedNotificationCenter.default().post(name: changedNotification, object: nil, userInfo: nil)
    }

    /// Keys whose values must never leave the Mac in a diagnostic bundle or `config export`.
    public static let sensitiveKeys: Set<String> = [
        "token", "accessToken", "refreshToken", "password", "secret", "apiKey", "togetherServer",
        "syncFolder", "backdropFile", "menuMusicFile", "screenshotsFolder", "fontsFolder", "customToolkit",
    ]

    /// A copy safe to show or export: paths that can identify the user are kept only as names,
    /// and anything that looks like a credential is removed.
    public static func redacted(_ object: [String: Any]) -> [String: Any] {
        var result: [String: Any] = [:]
        for (key, value) in object {
            let lower = key.lowercased()
            if sensitiveKeys.contains(key) || lower.contains("token") || lower.contains("password") || lower.contains("secret") {
                result[key] = "[redacted]"
            } else if key == "libraryFolders" || key == "gamesFolders" {
                result[key] = (value as? [String])?.map { URL(fileURLWithPath: $0).lastPathComponent } ?? []
            } else if key == "gamesFolder", let path = value as? String {
                result[key] = URL(fileURLWithPath: path).lastPathComponent
            } else if key == "profileName" {
                result[key] = "[redacted]"
            } else if key == "games" || key == "lastPlayed", let entries = value as? [String: Any] {
                var sanitized: [String: Any] = [:]
                for (path, entry) in entries {
                    var name = URL(fileURLWithPath: path).lastPathComponent
                    var suffix = 2
                    while sanitized[name] != nil { name = "\(URL(fileURLWithPath: path).lastPathComponent)#\(suffix)"; suffix += 1 }
                    sanitized[name] = entry
                }
                result[key] = sanitized
            } else {
                result[key] = value
            }
        }
        return result
    }
}