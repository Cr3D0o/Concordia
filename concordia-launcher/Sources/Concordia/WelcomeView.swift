import ConcordiaCore
import SwiftUI

/// The first tile of the games row: Welcome, selected when the launcher opens.
struct WelcomeTile: View {
    let size: CGFloat
    let focused: Bool
    @Environment(\.scale) private var scale

    var body: some View {
        let radius = size * 0.12
        ZStack {
            RoundedRectangle(cornerRadius: radius, style: .continuous).fill(Color.white.opacity(0.16))
            Image(systemName: "house.fill").font(.system(size: size * 0.36)).foregroundStyle(.white)
        }
        .frame(width: size, height: size)
        .shadow(color: .black.opacity(0.45), radius: focused ? 22 * scale : 10 * scale, y: 8 * scale)
        .focusRing(focused, radius: radius)
        .animation(Motion.focus, value: focused)
        .animation(Motion.layout, value: size)
        .accessibilityLabel(T.text(.welcome))
    }
}

/// What shows where a game's details do while the Welcome tile is selected. A Mac without an
/// engine is pointed at the engine picker before it tries to unlock anything.
struct WelcomeHero: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.scale) private var scale

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Welcome back, \(model.togetherUser?.displayName ?? model.preferences.profileName)")
                .font(.display(64 * scale, .light))
                .foregroundStyle(.white)
                .lineLimit(1)
                .minimumScaleFactor(0.5)
            Text("Pick a game to play \u{2192}")
                .font(.display(21 * scale))
                .foregroundStyle(.white.opacity(0.7))
                .padding(.top, 14 * scale)
            if model.needsEngine {
                VStack(alignment: .leading, spacing: 12 * scale) {
                    Label(T.text(.noToolkit), systemImage: "exclamationmark.triangle")
                        .font(.display(15 * scale, .medium))
                        .foregroundStyle(.white.opacity(0.72))
                    ConsoleButton(title: TE.text(.engineRefresh), symbol: "arrow.down.circle", focused: false, minWidth: 220) {
                        model.open(.settings)
                        model.refreshEngines(told: true)
                    }
                }
                .padding(.top, 24 * scale)
            }
        }
        .legible(14)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
