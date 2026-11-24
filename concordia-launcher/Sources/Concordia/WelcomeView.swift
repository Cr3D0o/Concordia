import ConcordiaCore
import SwiftUI

/// The screen a normal launch opens on: the library waits behind Continue, and a Mac without an
/// engine is pointed at the engine picker before it tries to unlock anything.
struct WelcomeView: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.scale) private var scale

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Spacer(minLength: 0)
            Text(T.text(.welcome))
                .font(.display(64 * scale, .light))
                .foregroundStyle(.white)
            Text(T.text(.welcomeSubtitle))
                .font(.display(21 * scale))
                .foregroundStyle(.white.opacity(0.7))
                .frame(maxWidth: 760 * scale, alignment: .leading)
                .padding(.top, 18 * scale)
            HStack(spacing: 16 * scale) {
                ConsoleButton(title: TPro.text(.continueStep), symbol: "arrow.right", focused: true, prominent: true, minWidth: 220) {
                    model.continueFromWelcome()
                }
                ConsoleButton(title: T.text(.settings), symbol: "gearshape", focused: false, minWidth: 180) {
                    model.open(.settings)
                }
            }
            .padding(.top, 36 * scale)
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
                .padding(.top, 28 * scale)
            }
            Spacer(minLength: 0)
            HintBar(options: false)
        }
        .padding(.horizontal, 110 * scale)
        .padding(.vertical, 80 * scale)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        .background(LinearGradient(colors: [.black.opacity(0.62), .black.opacity(0.08)], startPoint: .leading, endPoint: .trailing))
    }
}

extension AppModel {
    func continueFromWelcome() {
        Sounds.shared.play(.select)
        withAnimation(Motion.fade) { showWelcome = false }
    }

    /// Welcome takes the pad's Select and Back; everything else waits for Home.
    func welcomeCommand(_ command: Command) -> Bool {
        switch command {
        case .select, .back: continueFromWelcome()
        default: break
        }
        return true
    }
}
