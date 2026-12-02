import ElvoraCore
import SwiftUI

/// First start: one of the themes, then the games folder. Elvora has one language,
/// English. The first profile is local; Elvora has no account or sign-in. The two steps are
/// `AppModel.onboardingStepCount` for the view, the previews and the tests.
struct OnboardingView: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.scale) private var scale

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .center, spacing: 16 * scale) {
                ElvoraMark(size: 34 * scale, glow: true)
                VStack(alignment: .leading, spacing: 8 * scale) {
                    Text("ELVORA")
                        .font(.display(20 * scale, .medium))
                        .tracking(8 * scale)
                        .foregroundStyle(.white)
                    Text("EXECUTION · COMPATIBILITY · RUNTIME")
                        .font(.display(9 * scale, .medium))
                        .tracking(2.4 * scale)
                        .foregroundStyle(.white.opacity(0.45))
                }
            }
            .padding(.bottom, 34 * scale)
            HStack(spacing: 10 * scale) {
                ForEach(0..<AppModel.onboardingStepCount) { step in
                    Capsule()
                        .fill(Color.white.opacity(step <= model.onboardingStep ? 0.95 : 0.22))
                        .frame(width: step == model.onboardingStep ? 46 * scale : 18 * scale, height: 5 * scale)
                }
            }
            .animation(Motion.layout, value: model.onboardingStep)
            .spokenStatus(T.format(.onboardingStep, model.onboardingStep + 1, AppModel.onboardingStepCount))
            .padding(.bottom, 54 * scale)
            Group {
                switch model.onboardingStep {
                case 0: ThemeStep()
                default: FolderStep()
                }
            }
            .id(model.onboardingStep)
            .transition(.asymmetric(insertion: .opacity.combined(with: .offset(x: 40 * scale)), removal: .opacity.combined(with: .offset(x: -40 * scale))))
            Spacer(minLength: 0)
            HStack {
                if model.onboardingStep > 0 {
                    ConsoleButton(title: T.text(.back), symbol: "chevron.left", focused: false) { model.onboardingBack() }
                }
                Spacer()
                HintBar(options: false)
            }
        }
        .padding(.horizontal, 110 * scale)
        .padding(.vertical, 80 * scale)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(LinearGradient(colors: [.black.opacity(0.55), .black.opacity(0.1)], startPoint: .leading, endPoint: .trailing))
        .animation(Motion.layout, value: model.onboardingStep)
    }
}

private struct StepTitle: View {
    let title: String
    let subtitle: String
    @Environment(\.scale) private var scale

    var body: some View {
        VStack(alignment: .leading, spacing: 14 * scale) {
            Text(title).font(.display(54 * scale, .light)).foregroundStyle(.white)
            Text(subtitle).font(.display(19 * scale)).foregroundStyle(.white.opacity(0.7)).frame(maxWidth: 720 * scale, alignment: .leading)
        }
    }
}

private struct ThemeStep: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.scale) private var scale
    @Environment(\.themeStills) private var stills
    /// The collection is a curated wall now: eight columns, two rows, all visible at once.
    private var cardWidth: CGFloat { Theme.allCases.count > 4 ? 150 : 330 }
    private var columns: [GridItem] { Array(repeating: GridItem(.fixed(cardWidth * scale), spacing: 16 * scale), count: Theme.allCases.count > 4 ? 8 : Theme.allCases.count) }

    var body: some View {
        VStack(alignment: .leading, spacing: 46 * scale) {
            StepTitle(title: T.text(.chooseTheme), subtitle: T.text(.chooseThemeSubtitle))
            LazyVGrid(columns: columns, alignment: .leading, spacing: 18 * scale) {
                ForEach(Theme.allCases) { theme in
                    let focused = model.onboardingChoice == theme.rawValue
                    VStack(alignment: .leading, spacing: 8 * scale) {
                        Group {
                            if let still = stills[theme] {
                                Image(nsImage: still).resizable().aspectRatio(contentMode: .fill)
                            } else {
                                // Paused, a card stands still on one frame (BackgroundView draws
                                // it when the card gets its size).
                                ThemeBackground(theme: theme, paused: !focused)
                            }
                        }
                            .frame(width: cardWidth * scale, height: cardWidth * 0.5636 * scale)
                            .clipShape(RoundedRectangle(cornerRadius: 12 * scale, style: .continuous))
                            .focusRing(focused, radius: 12 * scale, width: 2)
                        HStack {
                            Text(theme.title).font(.display(14 * scale, focused ? .semibold : .regular)).foregroundStyle(.white).lineLimit(1)
                            Spacer()
                            Circle().fill(theme.defaultAccent.color).frame(width: 8 * scale, height: 8 * scale)
                        }
                    }
                    .frame(width: cardWidth * scale)
                    .scaleEffect(focused ? 1.04 : 0.97)
                    .opacity(focused ? 1 : 0.72)
                    .onTapGesture {
                        model.onboardingChoice = theme.rawValue
                        model.preferences.theme = theme
                        Sounds.shared.play(.move)
                    }
                    .spokenButton(theme.title, selected: focused) {
                        model.onboardingChoice = theme.rawValue
                        model.preferences.theme = theme
                        Sounds.shared.play(.move)
                    }
                }
            }
            .animation(Motion.focus, value: model.onboardingChoice)
        }
    }
}

private struct FolderStep: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.scale) private var scale

    var body: some View {
        VStack(alignment: .leading, spacing: 46 * scale) {
            StepTitle(title: T.text(.chooseFolder), subtitle: T.text(.chooseFolderSubtitle))
            VStack(alignment: .leading, spacing: 22 * scale) {
                HStack(spacing: 18 * scale) {
                    ConsoleButton(title: model.preferences.libraryFolders.isEmpty ? T.text(.pickFolder) : T.text(.changeFolder), symbol: "folder", focused: model.onboardingChoice == 0, minWidth: 220) {
                        model.onboardingChoice = 0
                        model.pickGamesFolder(first: true)
                    }
                    if !model.preferences.libraryFolders.isEmpty {
                        ConsoleButton(title: TPro.text(.continueStep), symbol: "arrow.right", focused: model.onboardingChoice == 1, prominent: true, minWidth: 180) {
                            model.onboardingChoice = 1
                            model.onboardingConfirm()
                        }
                    }
                }
                if let folder = model.preferences.libraryFolders.first {
                    HStack(spacing: 14 * scale) {
                        Image(systemName: model.scanning ? "magnifyingglass" : (model.games.isEmpty ? "questionmark.folder" : "checkmark.circle.fill"))
                            .foregroundStyle(model.games.isEmpty && !model.scanning ? .white.opacity(0.7) : model.accent)
                        VStack(alignment: .leading, spacing: 4 * scale) {
                            Text(model.scanning ? T.text(.scanning) : (model.games.isEmpty ? T.text(.noGamesFound) : T.format(.gamesFound, model.games.count)))
                                .font(.display(18 * scale, .medium)).foregroundStyle(.white)
                            Text(folder).font(.display(13 * scale)).foregroundStyle(.white.opacity(0.5)).lineLimit(1).truncationMode(.middle)
                        }
                    }
                    .font(.system(size: 22 * scale))
                    .padding(20 * scale)
                    .frame(maxWidth: 640 * scale, alignment: .leading)
                    .glass(16 * scale)
                    if !model.games.isEmpty {
                        HStack(spacing: 12 * scale) {
                            ForEach(model.games.prefix(8)) { game in
                                GameTile(game: game, size: 84 * scale, focused: false)
                            }
                        }
                        .transition(.opacity)
                    }
                }
            }
            .animation(Motion.layout, value: model.games.count)
        }
    }
}

extension AppModel {
    var onboardingChoice: Int {
        get { onboardingChoices[onboardingStep] ?? defaultChoice(onboardingStep) }
        set { onboardingChoices[onboardingStep] = newValue }
    }

    private func defaultChoice(_ step: Int) -> Int {
        switch step {
        case 0: return preferences.theme.rawValue
        default: return preferences.libraryFolders.isEmpty ? 0 : 1
        }
    }

    func onboardingCommand(_ command: Command) -> Bool {
        let count = onboardingStep == 0 ? Theme.allCases.count : (preferences.libraryFolders.isEmpty ? 1 : 2)
        switch command {
        case .left, .right:
            let next = onboardingChoice + (command == .right ? 1 : -1)
            if next >= 0 && next < count { onboardingChoice = next; previewChoice(); Sounds.shared.play(.move) }
        case .select:
            onboardingConfirm()
        case .back:
            onboardingBack()
        default:
            break
        }
        return true
    }

    /// The theme step shows its choice at once.
    private func previewChoice() {
        if onboardingStep == 0 { preferences.theme = Theme(rawValue: onboardingChoice) ?? .cosmic }
    }

    func onboardingConfirm() {
        switch onboardingStep {
        case 0:
            preferences.theme = Theme(rawValue: onboardingChoice) ?? .cosmic
            advance()
        case 1:
            if onboardingChoice == 1 && !preferences.libraryFolders.isEmpty {
                if !preferences.onboarded && !profiles.book.profiles.isEmpty {
                    finishOnboarding()
                } else {
                    createOfflineProfile()
                }
            } else {
                pickGamesFolder(first: true)
                onboardingChoice = 1
            }
        default:
            break
        }
    }

    private func advance() {
        Sounds.shared.play(.select)
        withAnimation(Motion.layout) { onboardingStep += 1 }
    }

    func onboardingBack() {
        guard onboardingStep > 0 else { return }
        Sounds.shared.play(.back)
        withAnimation(Motion.layout) { onboardingStep -= 1 }
    }

    func finishOnboarding() {
        Sounds.shared.play(.unlocked)
        withAnimation(.easeInOut(duration: 0.7)) { preferences.onboarded = true }
        focus = .tiles
        if games.isEmpty { rescan() }
    }
}

