import AppKit
import ElvoraCore
import Foundation

/// A user-saved Studio recipe, separate from the built-in quick recipes. Recipes are appearance
/// data only; they neither reference files nor change the theme's palette unless the user applies
/// them, and applying one never overwrites the theme until the normal Studio save runs.
struct SavedThemePreset: Codable, Equatable, Identifiable, Sendable {
    var id: String
    var name: String
    var appearance: ThemeAppearance

    init(id: String = UUID().uuidString.lowercased(), name: String, appearance: ThemeAppearance) {
        self.id = id
        self.name = name
        self.appearance = appearance
    }
}

enum SavedThemePresetStore {
    private static let key = "Elvora.savedAppearancePresets"

    static func load() -> [SavedThemePreset] {
        guard let data = UserDefaults.standard.data(forKey: key),
              let presets = try? JSONDecoder().decode([SavedThemePreset].self, from: data) else { return [] }
        return presets.filter { !$0.name.trimmingCharacters(in: .whitespaces).isEmpty }
    }

    static func save(_ presets: [SavedThemePreset]) {
        guard let data = try? JSONEncoder().encode(presets) else { return }
        UserDefaults.standard.set(data, forKey: key)
    }
}

/// The one target the native colour panel talks to. macOS keeps the panel alive across windows,
/// so the target is a singleton and the current recipe owns the closure.
@MainActor
final class ColorPanelTarget: NSObject {
    static let shared = ColorPanelTarget()
    var handler: ((NSColor) -> Void)?

    @objc func changed(_ sender: NSColorPanel) {
        handler?(sender.color)
    }
}
