import ConcordiaCore
import SwiftUI

/// Family controls are removed from the launcher. The server still has family data, but this
/// launcher no longer reads it, applies age or play-time gates, hides social features, or shows
/// family notices.
extension AppModel {
    func refreshFamily() {}

    var familyRules: FamilyRestrictions? { nil }

    /// Play, unlock and join without a family check.
    func familyGate(_ game: Game, then go: @escaping @MainActor () -> Void) { go() }

    func familyPrimary(_ game: Game, _ state: GameState) -> (title: String, symbol: String)? { nil }
    func familyPrimaryAction(_ game: Game) -> Bool { false }

    func familyPlayed(_ game: Game, from start: Date, session: String?) {}

    func familyGameStarted() {}
    func familyGameEnded() {}

    func familyAllows(_ feature: FamilyFeature) -> Bool { true }
    func familyPermits(_ feature: FamilyFeature) -> Bool { true }

    func familyMessage(_ error: Error) -> String? { nil }

    func askParentToAdd(_ handle: String) {}

    func familyNotificationText(_ note: TogetherNotification) -> String? { nil }

    func familyRows() -> [PanelRow] { [] }
}
