import Foundation

/// The engine identity a title belongs to. ARCANE owns PlayStation execution; VX is the Elvora
/// identity for the separate, externally executed VIctory Xbox runtime.
///
/// This is deliberately only an identity and a routing key. It does not claim that ARCANE's native
/// renderer is wired into the current PlayStation play path, or that VX contains VIctory code.
public enum ConsoleEngine: String, CaseIterable, Codable, Sendable, Identifiable {
    case arcane
    case vx

    public var id: String { rawValue }

    /// The short name shown in the launcher. VX is an abbreviation, not a rename of upstream
    /// VIctory: attribution and the GPL process boundary still use the upstream name.
    public var name: String {
        switch self {
        case .arcane: return "ARCANE"
        case .vx: return "VX"
        }
    }

    public var platform: String {
        switch self {
        case .arcane: return "PlayStation"
        case .vx: return "Xbox"
        }
    }

    /// The expansion used in documentation. VX is an Elvora identity, not a rename of the
    /// upstream VIctory project or its `VICTORY_*` process contract.
    public var expansion: String {
        switch self {
        case .arcane: return "Advanced Runtime for Compatibility And Native Execution"
        case .vx: return "Victory eXecution"
        }
    }

    /// Xbox images use VX. Every other recognised dump (ELF, SELF/container, or unreadable) is a
    /// PlayStation dump and belongs to ARCANE.
    public static func forExecutable(_ executable: Game.Executable) -> ConsoleEngine {
        executable == .xbox ? .vx : .arcane
    }

    public static func forGame(_ game: Game) -> ConsoleEngine {
        game.xbox == nil ? .arcane : .vx
    }
}
