import Foundation

/// One-time move from the pre-Elvora name. Existing profiles, pictures, settings, toolkits and
/// downloads stay where the app now looks for them; nothing is deleted.
public enum LegacyBrand {
    public static let oldName = "Concordia"
    public static let oldBundleIdentifier = "org.concordia.launcher"
    public static let newName = "Elvora"

    /// Call once before the first model is made.
    public static func migrate() {
        migrateSupportFolder()
        migrateScreenshots()
        migratePreferences()
    }

    /// The gallery looked in ~/Pictures/Concordia before the rename. Move it once so the
    /// screenshots taken then are still in the gallery; a folder already at the new name wins.
    static func migrateScreenshots(in pictures: URL? = nil) {
        let manager = FileManager.default
        guard let pictures = pictures ?? manager.urls(for: .picturesDirectory, in: .userDomainMask).first else { return }
        let old = pictures.appendingPathComponent(oldName, isDirectory: true)
        let new = pictures.appendingPathComponent(newName, isDirectory: true)
        guard manager.fileExists(atPath: old.path) else { return }
        if !manager.fileExists(atPath: new.path) {
            do {
                try manager.moveItem(at: old, to: new)
            } catch {
                try? manager.copyItem(at: old, to: new)
            }
            return
        }
        // A new-build launch can make the destination first: bring over the shots only it lacks.
        guard let shots = try? manager.contentsOfDirectory(at: old, includingPropertiesForKeys: nil) else { return }
        for shot in shots {
            let destination = new.appendingPathComponent(shot.lastPathComponent)
            guard !manager.fileExists(atPath: destination.path) else { continue }
            try? manager.copyItem(at: shot, to: destination)
        }
    }

    static func migrateSupportFolder(in support: URL? = nil) {
        let manager = FileManager.default
        guard let support = support ?? manager.urls(for: .applicationSupportDirectory, in: .userDomainMask).first else { return }
        let old = support.appendingPathComponent(oldName, isDirectory: true)
        let new = support.appendingPathComponent(newName, isDirectory: true)
        guard manager.fileExists(atPath: old.path) else { return }
        if !manager.fileExists(atPath: new.path) {
            do {
                try manager.moveItem(at: old, to: new)
            } catch {
                // The old app may still hold a file open: a copy keeps this launch usable.
                try? manager.copyItem(at: old, to: new)
            }
            return
        }
        // A new folder exists from an earlier launch: bring over only what is missing.
        guard let children = try? manager.contentsOfDirectory(at: old, includingPropertiesForKeys: nil) else { return }
        for child in children {
            let destination = new.appendingPathComponent(child.lastPathComponent)
            guard !manager.fileExists(atPath: destination.path) else { continue }
            try? manager.copyItem(at: child, to: destination)
        }
    }

    private static func migratePreferences() {
        guard let old = UserDefaults(suiteName: oldBundleIdentifier),
              let domain = old.persistentDomain(forName: oldBundleIdentifier) else { return }
        let new = UserDefaults.standard
        for (key, value) in domain {
            let renamed = key.replacingOccurrences(of: oldName, with: newName)
            guard new.object(forKey: renamed) == nil else { continue }
            new.set(value, forKey: renamed)
        }
    }
}
