import AppKit
import ElvoraCore
import SwiftUI

/// Settings → Themes, rebuilt as a console shelf. A large hero previews the theme that is about
/// to be used, and every card is a miniature of the real home with that theme's own tokens —
/// never a coloured poster with invented chrome. The chooser's own surface is a fixed dark
/// console palette, so browsing does not repaint the room each time a theme is tried.
struct ThemeGalleryView: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.scale) private var scale
    @Environment(\.previewRender) private var previewRender

    private var chrome: ThemeTokens { .gallery }

    var body: some View {
        ZStack {
            galleryBackdrop
            if previewRender {
                VStack(spacing: 0) {
                    header
                    galleryContent
                        .padding(.horizontal, 64 * scale)
                        .padding(.top, 6 * scale)
                    Spacer(minLength: 0)
                }
            } else {
                GeometryReader { proxy in
                    VStack(spacing: 0) {
                        header
                        ScrollView(.vertical, showsIndicators: false) {
                            galleryContent
                                .padding(.horizontal, 64 * scale)
                                .padding(.top, 8 * scale)
                                .padding(.bottom, 42 * scale)
                        }
                    }
                    .frame(width: proxy.size.width, height: proxy.size.height, alignment: .topLeading)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .onAppear {
            model.panelInRows = true
            if case .idle = model.hub { model.loadHub() }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(T.text(.themes))
    }

    /// The theme stays visible, smoked like the home's own legibility layer. No second frost
    /// sheet: the gallery should feel laid over the console, not like a settings dialog.
    private var galleryBackdrop: some View {
        let light = model.displayedStyle.isLight
        return ZStack {
            Color.black.opacity(GalleryScrim.base(light: light))
            LinearGradient(stops: [.init(color: .black.opacity(GalleryScrim.top(light: light)), location: 0),
                                   .init(color: .black.opacity(GalleryScrim.middle(light: light)), location: 0.42),
                                   .init(color: .black.opacity(GalleryScrim.bottom(light: light)), location: 1)],
                           startPoint: .top, endPoint: .bottom)
        }
        .ignoresSafeArea()
        .allowsHitTesting(false)
    }

    private var galleryContent: some View {
        VStack(alignment: .leading, spacing: 30 * scale) {
            hero
            quickLooks
            builtIns
            customThemesSection
            hub
        }
    }

    private var header: some View {
        HStack(alignment: .top, spacing: 24 * scale) {
            VStack(alignment: .leading, spacing: 7 * scale) {
                HStack(spacing: 13 * scale) {
                    Text(T.text(.themes)).font(.display(42 * scale, .light)).foregroundStyle(chrome.text)
                    Text("\(Theme.allCases.count + model.designs.count)")
                        .font(.display(13 * scale, .semibold))
                        .foregroundStyle(chrome.muted)
                        .padding(.horizontal, 9 * scale).padding(.vertical, 4 * scale)
                        .background(Capsule().fill(chrome.card.opacity(0.7)))
                        .overlay(Capsule().strokeBorder(chrome.border, lineWidth: 1))
                }
                Text(T.text(.themeGallerySubtitle))
                    .font(.display(14.5 * scale)).foregroundStyle(chrome.muted)
                    .lineLimit(2)
            }
            Spacer()
            HStack(spacing: 10 * scale) {
                Button { model.chooseThemeFile() } label: {
                    Label(T.text(.themeGalleryImport), systemImage: "square.and.arrow.down")
                        .font(.display(13 * scale, .medium))
                }
                .buttonStyle(ThemePillButtonStyle(tokens: chrome))
                Button { model.backFromThemes() } label: {
                    Image(systemName: "xmark").font(.system(size: 14 * scale, weight: .semibold))
                        .frame(width: 34 * scale, height: 34 * scale)
                }
                .buttonStyle(ThemePillButtonStyle(tokens: chrome, round: true))
                .accessibilityLabel(T.text(.close))
            }
        }
        .padding(.horizontal, 64 * scale)
        .padding(.top, 44 * scale)
        .padding(.bottom, 10 * scale)
    }

    /// The active theme, or the trial, at the size where its glass, hairline and type can be
    /// judged. Applying and stopping happen here; the bottom bar is gone.
    private var hero: some View {
        let design = model.displayedDesign ?? model.displayedStyle.previewDesign
        let previewing = model.themePreview != nil
        return HStack(alignment: .top, spacing: 30 * scale) {
            VStack(alignment: .leading, spacing: 11 * scale) {
                HStack(spacing: 7 * scale) {
                    Circle().fill(chrome.accent).frame(width: 6 * scale, height: 6 * scale)
                    Text(previewing ? T.text(.themeGalleryPreview).uppercased() : T.text(.themeActive).uppercased())
                        .font(.display(10 * scale, .semibold)).tracking(1.5 * scale)
                        .foregroundStyle(chrome.muted)
                }
                Text(design.name)
                    .font(.display(42 * scale, .light))
                    .foregroundStyle(chrome.text)
                    .lineLimit(1)
                    .minimumScaleFactor(0.68)
                Text(heroDetail)
                    .font(.display(14.5 * scale))
                    .foregroundStyle(chrome.muted)
                    .lineLimit(2)
                paletteDots(design)
                HStack(spacing: 10 * scale) { heroActions(previewing: previewing) }
                    .padding(.top, 4 * scale)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            ThemePreviewScene(design: design, style: model.displayedStyle,
                              game: previewGame, sizeText: previewSize,
                              backgroundURL: heroBackground, artworkURL: previewArtwork)
                .frame(width: 560 * scale, height: 315 * scale)
                .clipShape(RoundedRectangle(cornerRadius: 20 * scale, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 20 * scale, style: .continuous)
                    .strokeBorder(chrome.border, lineWidth: 1))
                .shadow(color: .black.opacity(0.5), radius: 24 * scale, y: 12 * scale)
        }
    }

    @ViewBuilder private func heroActions(previewing: Bool) -> some View {
        if previewing {
            Button(heroPrimaryTitle) { applyHero() }
                .buttonStyle(ThemePrimaryButtonStyle(tokens: chrome, height: 38 * scale, fontSize: 13.5 * scale))
            Button(T.text(.themeGalleryCancel)) { cancelPreview() }
                .buttonStyle(ThemePillButtonStyle(tokens: chrome, height: 38 * scale, fontSize: 13 * scale))
        } else {
            HStack(spacing: 7 * scale) {
                Image(systemName: "checkmark").font(.system(size: 11 * scale, weight: .semibold))
                Text(T.text(.themeActive)).font(.display(12.5 * scale, .medium))
            }
            .foregroundStyle(chrome.text.opacity(0.86))
            .padding(.horizontal, 14 * scale)
            .frame(height: 36 * scale)
            .background(Capsule().fill(chrome.card.opacity(0.72)))
            .overlay(Capsule().strokeBorder(chrome.border, lineWidth: 1))
        }
    }

    /// A Hub theme can be tried before it is installed. The preview value is already the model's
    /// `themePreview`; this lookup keeps “install” and “use” in one place instead of a second
    /// local state that could survive an arrow-key move to another theme.
    private var pendingHub: ThemeHub.Theme? {
        guard case .design(let design) = model.themePreview,
              !model.designs.contains(where: { $0.id == design.id }),
              case .loaded(let shared) = model.hub else { return nil }
        return shared.first { $0.id == design.id }
    }

    private var heroPrimaryTitle: String {
        pendingHub == nil ? T.text(.themeGalleryApply) : T.text(.installThemeFile)
    }

    private func applyHero() {
        model.applyThemePreview()
    }

    private func cancelPreview() {
        model.cancelThemePreview()
    }

    /// Starting a preset, installing a Hub theme or entering the Studio abandons a trial; without
    /// this the hero could keep showing the old trial after the real active theme had changed.
    private func endTrial() {
        if model.themePreview != nil { model.discardThemePreview() }
    }

    private var heroDetail: String {
        switch model.themePreview {
        case .builtin(let theme): return theme.detail
        case .design(let design): return byLine(design)
        case nil:
            if let design = model.activeDesign { return byLine(design) }
            return model.displayedStyle.detail
        }
    }

    private func byLine(_ design: ThemeDesign) -> String {
        design.author.isEmpty ? T.text(.themeGalleryCustom) : T.format(.themeBy, design.author)
    }

    private func paletteDots(_ design: ThemeDesign) -> some View {
        HStack(spacing: 6 * scale) {
            ForEach(Array([design.deep, design.middle, design.bright, design.accent].enumerated()), id: \.offset) { _, hex in
                Circle().fill(ThemeDesign.rgb(hex).map { Color(rgb: $0) } ?? .white)
                    .frame(width: 9 * scale, height: 9 * scale)
                    .overlay(Circle().strokeBorder(.white.opacity(0.22), lineWidth: 0.6))
            }
        }
    }

    private var quickLooks: some View {
        VStack(alignment: .leading, spacing: 10 * scale) {
            sectionLabel(T.text(.themeGalleryQuickPreset), symbol: "wand.and.stars")
            HStack(spacing: 8 * scale) {
                ForEach(ThemePreset.allCases) { preset in
                    Button { endTrial(); model.applyPreset(preset) } label: {
                        HStack(spacing: 6 * scale) {
                            Image(systemName: preset.symbol).font(.system(size: 10.5 * scale, weight: .semibold))
                            Text(preset.title).font(.display(12 * scale, .medium))
                        }
                        .foregroundStyle(chrome.text.opacity(0.84))
                        .padding(.horizontal, 12 * scale).frame(height: 30 * scale)
                        .background(Capsule().fill(chrome.card.opacity(0.62)))
                        .overlay(Capsule().strokeBorder(chrome.border, lineWidth: 1))
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    private var builtIns: some View {
        VStack(alignment: .leading, spacing: 12 * scale) {
            HStack {
                sectionLabel(T.text(.themeGalleryBuiltIn), symbol: "square.grid.2x2")
                Spacer()
                Text(T.format(.themeBy, "Elvora"))
                    .font(.display(11 * scale, .medium)).foregroundStyle(chrome.muted)
            }
            GalleryGrid(items: Array(Theme.allCases), columns: 4, spacing: 22 * scale) { theme in
                ThemeGalleryCard(design: theme.previewDesign, style: theme, chrome: chrome, scale: scale,
                                 active: model.activeDesign == nil && model.preferences.theme == theme,
                                 previewing: isPreviewing(.builtin(theme)),
                                 game: previewGame, sizeText: previewSize, artworkURL: previewArtwork,
                                 description: theme.detail,
                                 onPreview: { model.previewTheme(theme) })
            }
        }
    }

    private var customThemesSection: some View {
        VStack(alignment: .leading, spacing: 12 * scale) {
            HStack {
                sectionLabel(T.text(.themeGalleryCustom), symbol: "paintpalette.fill")
                Spacer()
                Button { model.chooseThemeFile() } label: {
                    Label(T.text(.themeGalleryImport), systemImage: "plus")
                        .font(.display(11.5 * scale, .medium)).foregroundStyle(chrome.muted)
                }
                .buttonStyle(.plain)
            }
            if model.designs.isEmpty {
                Text(T.text(.themeGalleryNoCustom))
                    .font(.display(14 * scale)).foregroundStyle(chrome.muted)
                    .padding(.vertical, 8 * scale)
            } else {
                GalleryGrid(items: model.designs, columns: 4, spacing: 22 * scale) { design in
                    VStack(spacing: 8 * scale) {
                        ThemeGalleryCard(design: design, style: Theme(rawValue: design.style) ?? .cosmic,
                                         chrome: chrome, scale: scale,
                                         active: model.activeDesign?.id == design.id,
                                         previewing: isPreviewing(.design(design)),
                                         game: previewGame, sizeText: previewSize, artworkURL: previewArtwork,
                                         backgroundURL: model.themes.file(design.background, of: design),
                                         description: design.author.isEmpty ? T.text(.themeGalleryCustom) : T.format(.themeBy, design.author),
                                         showAuthor: false,
                                         onPreview: { model.previewTheme(design) })
                        HStack(spacing: 7 * scale) {
                            galleryAction(T.text(.themeGalleryCustomize), symbol: "slider.horizontal.3") {
                                endTrial()
                                model.activate(design)
                                model.openStudio()
                            }
                            galleryAction(T.text(.themeGalleryDuplicate), symbol: "plus.square.on.square") {
                                endTrial()
                                model.duplicateDesign(design)
                            }
                            galleryAction(T.text(.themeGalleryExport), symbol: "square.and.arrow.up") {
                                _ = model.export(design)
                            }
                            galleryAction(T.text(.deleteTheme), symbol: "trash") {
                                endTrial()
                                model.deleteDesign(design)
                            }
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder private var hub: some View {
        VStack(alignment: .leading, spacing: 12 * scale) {
            HStack {
                sectionLabel(T.text(.themesHub), symbol: "square.and.arrow.down")
                Spacer()
                Button { model.loadHub(again: true) } label: {
                    Image(systemName: "arrow.clockwise").font(.system(size: 12 * scale, weight: .semibold))
                }
                .buttonStyle(.plain).foregroundStyle(chrome.muted)
                .accessibilityLabel(T.text(.hubLoading))
            }
            switch model.hub {
            case .idle, .loading:
                Text(T.text(.hubLoading)).font(.display(14 * scale)).foregroundStyle(chrome.muted)
            case .failed:
                Button { model.loadHub(again: true) } label: {
                    Label(T.text(.hubFailed), systemImage: "arrow.clockwise").font(.display(14 * scale))
                }.buttonStyle(.plain).foregroundStyle(chrome.muted)
            case .loaded(let shared) where shared.isEmpty:
                Text(T.text(.hubEmpty)).font(.display(14 * scale)).foregroundStyle(chrome.muted)
            case .loaded(let shared):
                GalleryGrid(items: shared, columns: 4, spacing: 22 * scale) { theme in
                    let installed = model.designs.first { $0.id == theme.id }
                    ThemeHubGalleryCard(theme: theme, chrome: chrome, scale: scale,
                                        game: previewGame, sizeText: previewSize, artworkURL: previewArtwork,
                                        backgroundURL: installed.flatMap { model.themes.file($0.background, of: $0) },
                                        installed: installed,
                                        previewing: isPreviewing(.design(theme.design)),
                                        onInstall: { endTrial(); model.installFromHub(theme) },
                                        onPreview: { model.previewTheme(theme.design) })
                }
            }
        }
    }

    private var previewGame: Game? { model.homePreviewGame ?? model.games.first }

    private var previewArtwork: URL? {
        guard model.preferences.gameArtwork, let game = previewGame else { return nil }
        return game.background
    }

    private var heroBackground: URL? {
        guard let design = model.displayedDesign else { return nil }
        return model.themes.file(design.background, of: design)
    }

    private var previewSize: String? {
        guard let game = previewGame, let bytes = model.sizes[game.id], bytes > 0 else { return nil }
        return bytes.byteText
    }

    private func isPreviewing(_ preview: AppModel.ThemePreview) -> Bool {
        model.themePreview == preview
    }

    private func sectionLabel(_ text: String, symbol: String) -> some View {
        HStack(spacing: 8 * scale) {
            Image(systemName: symbol).font(.system(size: 11 * scale, weight: .semibold))
            Text(text).font(.display(11 * scale, .semibold)).tracking(1.35 * scale)
        }
        .foregroundStyle(chrome.muted)
        .textCase(.uppercase)
    }

    private func galleryAction(_ title: String, symbol: String, run: @escaping () -> Void) -> some View {
        Button(action: run) {
            Label(title, systemImage: symbol)
                .labelStyle(.iconOnly)
                .font(.display(11 * scale, .medium))
                .frame(maxWidth: .infinity)
                .frame(height: 27 * scale)
        }
        .buttonStyle(ThemePillButtonStyle(tokens: chrome))
        .help(title)
        .accessibilityLabel(title)
    }
}

/// A theme card is a miniature of the applied home, not a separate poster. Its chrome is the
/// gallery's fixed dark palette; the theme's own tokens live inside the scene, so the cards can
/// be compared without the room changing colour.
private struct ThemeGalleryCard: View {
    let design: ThemeDesign
    let style: Theme
    let chrome: ThemeTokens
    let scale: CGFloat
    let active: Bool
    let previewing: Bool
    let game: Game?
    let sizeText: String?
    var artworkURL: URL? = nil
    var backgroundURL: URL? = nil
    let description: String?
    var showAuthor = true
    let onPreview: () -> Void

    @State private var hovering = false

    var body: some View {
        Button(action: onPreview) {
            VStack(alignment: .leading, spacing: 0) {
                ZStack(alignment: .topTrailing) {
                    CardAspect {
                        ThemePreviewScene(design: design, style: style, game: game,
                                          sizeText: sizeText, backgroundURL: backgroundURL,
                                          artworkURL: artworkURL)
                    }
                        .clipShape(RoundedRectangle(cornerRadius: 16 * scale, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: 16 * scale, style: .continuous)
                            .strokeBorder(borderColor, lineWidth: previewing || active ? 2 : 1))
                        .shadow(color: shadowColor, radius: (previewing ? 18 : 12) * scale, y: 7 * scale)
                    if active || previewing {
                        HStack(spacing: 4 * scale) {
                            Image(systemName: previewing ? "eye.fill" : "checkmark")
                            Text(previewing ? T.text(.themeGalleryPreview).uppercased() : T.text(.themeActive).uppercased())
                        }
                        .font(.system(size: 8.5 * scale, weight: .bold, design: .rounded)).tracking(0.6 * scale)
                        .foregroundStyle(chrome.onAccent)
                        .padding(.horizontal, 8 * scale).padding(.vertical, 4 * scale)
                        .background(Capsule().fill(chrome.accent))
                        .padding(10 * scale)
                    }
                }
                VStack(alignment: .leading, spacing: 3 * scale) {
                    HStack(spacing: 7 * scale) {
                        Text(design.name).font(.display(15 * scale, .semibold)).foregroundStyle(chrome.text).lineLimit(1)
                        Spacer(minLength: 0)
                        palette
                    }
                    Text(description ?? style.detail)
                        .font(.display(11.5 * scale)).foregroundStyle(chrome.muted)
                        .lineLimit(1).truncationMode(.tail)
                    if showAuthor, !design.author.isEmpty, design.author != "Elvora" {
                        Text(T.format(.themeBy, design.author)).font(.display(10 * scale))
                            .foregroundStyle(chrome.muted.opacity(0.82)).lineLimit(1)
                    }
                }
                .padding(.top, 9 * scale)
                .padding(.horizontal, 2 * scale)
            }
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .scaleEffect(hovering ? 1.008 : 1)
        .animation(Motion.focus, value: hovering)
        .accessibilityLabel(design.name)
        .accessibilityValue(active ? T.text(.themeActive) : (previewing ? T.text(.themeGalleryPreview) : ""))
    }

    private var borderColor: Color {
        if previewing || active { return chrome.accent }
        return hovering ? chrome.text.opacity(0.45) : chrome.border
    }

    private var shadowColor: Color {
        if previewing { return chrome.glow.opacity(0.28) }
        return .black.opacity(hovering ? 0.45 : 0.22)
    }

    private var palette: some View {
        HStack(spacing: 3 * scale) {
            ForEach(Array([design.deep, design.middle, design.bright, design.accent].enumerated()), id: \.offset) { _, hex in
                Circle().fill(ThemeDesign.rgb(hex).map { Color(rgb: $0) } ?? .white)
                    .frame(width: 7 * scale, height: 7 * scale)
                    .overlay(Circle().strokeBorder(.white.opacity(0.22), lineWidth: 0.5))
            }
        }
    }
}

private struct ThemeHubGalleryCard: View {
    let theme: ThemeHub.Theme
    let chrome: ThemeTokens
    let scale: CGFloat
    let game: Game?
    let sizeText: String?
    let artworkURL: URL?
    let backgroundURL: URL?
    let installed: ThemeDesign?
    let previewing: Bool
    let onInstall: () -> Void
    let onPreview: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8 * scale) {
            ThemeGalleryCard(design: theme.design, style: Theme(rawValue: theme.design.style) ?? .cosmic,
                             chrome: chrome, scale: scale, active: false, previewing: previewing,
                             game: game, sizeText: sizeText, artworkURL: artworkURL, backgroundURL: backgroundURL,
                             description: T.format(.themeBy, theme.design.author),
                             showAuthor: false, onPreview: onPreview)
            HStack(spacing: 7 * scale) {
                Text("v\(theme.design.version)").font(.display(10 * scale)).foregroundStyle(chrome.muted).lineLimit(1)
                Spacer()
                let update = installed.map { $0.version < theme.design.version } ?? false
                Button(installed == nil ? T.text(.installThemeFile) : update ? "Update" : T.text(.themeGalleryPreview)) {
                    installed == nil || update ? onInstall() : onPreview()
                }
                .font(.display(10.5 * scale, .semibold))
                .buttonStyle(ThemePillButtonStyle(tokens: chrome))
            }
        }
    }
}

/// The gallery's own smoking. Dark themes keep their backdrop readable through a light scrim;
/// a light theme (Whiteout) gets a stronger one so the fixed light captions stay above AA.
/// Exposed so the contrast regression test measures the same numbers the view draws.
enum GalleryScrim {
    static func base(light: Bool) -> Double { light ? 0.64 : 0.34 }
    static func top(light: Bool) -> Double { 0.72 }
    static func middle(light: Bool) -> Double { light ? 0.46 : 0.24 }
    static func bottom(light: Bool) -> Double { light ? 0.70 : 0.66 }

    /// Black's alpha where the middle gradient ends, over the base fill.
    static func effective(light: Bool) -> Double {
        let base = base(light: light)
        return base + middle(light: light) * (1 - base)
    }
}

/// A 16:9 box whose height comes from the width the grid actually gives it. A plain
/// `aspectRatio` on a flexible view collapses in the offscreen `ImageRenderer`, and a fixed
/// height turns into a 2:1 card in a wide window; a tiny layout does both correctly.
private struct CardAspect: Layout {
    var ratio: CGFloat = 9.0 / 16.0

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? 351
        return CGSize(width: width, height: width * ratio)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for subview in subviews {
            subview.place(at: CGPoint(x: bounds.minX, y: bounds.minY),
                          proposal: ProposedViewSize(width: bounds.width, height: bounds.height))
        }
    }
}

/// A non-lazy four-column grid. `LazyVGrid` inside a ScrollView is not laid out by the offscreen
/// preview renderer, and the gallery has only sixteen cards: an HStack row is both predictable
/// and cheap, while keeping equal card widths. The live and offscreen galleries now share the
/// same four columns, so a preview render is the layout a person sees.
private struct GalleryGrid<Item: Identifiable, Card: View>: View {
    let items: [Item]
    let columns: Int
    let spacing: CGFloat
    @ViewBuilder let card: (Item) -> Card

    var body: some View {
        VStack(spacing: spacing) {
            ForEach(Array(stride(from: 0, to: items.count, by: columns)), id: \.self) { start in
                HStack(alignment: .top, spacing: spacing) {
                    ForEach(0..<columns, id: \.self) { offset in
                        if items.indices.contains(start + offset) {
                            card(items[start + offset]).frame(maxWidth: .infinity)
                        } else {
                            Color.clear.frame(maxWidth: .infinity)
                        }
                    }
                }
            }
        }
    }
}

/// Preview stills are rendered once, on demand, and cached. They are intentionally small: a
/// gallery of 16 themes must not allocate sixteen full-screen Metal surfaces. The key covers the
/// whole background grade, so a Studio edit cannot leave a stale picture behind.
@MainActor
enum ThemePreviewCache {
    private static var images: [String: NSImage] = [:]

    static func key(for design: ThemeDesign) -> String {
        let background = design.resolvedAppearance.background
        return [
            design.id, "\(design.version)", "\(design.style)",
            design.deep, design.middle, design.bright, design.background ?? "",
            background.kind.rawValue, background.topColor, background.bottomColor,
            "\(background.brightness)", "\(background.saturation)", "\(background.blur)",
            "\(background.opacity)", "\(background.animationSpeed)", "\(background.intensity)",
            "\(background.vignette)", "\(background.gradientAngle)",
            "\(background.particleDensity)", "\(background.contrastOverlay)",
        ].joined(separator: "|")
    }

    static func image(for design: ThemeDesign) -> NSImage? {
        let key = key(for: design)
        if let cached = images[key] { return cached }
        let style = Theme(rawValue: design.style) ?? .cosmic
        let image = BackgroundView.still(theme: style, palette: design.palette, width: 720, height: 405, time: 210,
                                         settings: design.resolvedAppearance.background)
        if let image { images[key] = image }
        return image
    }

    static func clear() { images.removeAll() }
}

private struct ThemePillButtonStyle: ButtonStyle {
    let tokens: ThemeTokens
    var round = false
    var height: CGFloat = 34
    var fontSize: CGFloat = 13

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.display(fontSize, .medium))
            .foregroundStyle(tokens.text.opacity(configuration.isPressed ? 0.65 : 0.86))
            .padding(.horizontal, round ? 0 : 13)
            .frame(width: round ? height : nil, height: height)
            .background(Capsule().fill(tokens.card.opacity(configuration.isPressed ? 0.95 : 0.66)))
            .overlay(Capsule().strokeBorder(tokens.border, lineWidth: 1))
            .contentShape(Capsule())
    }
}

private struct ThemePrimaryButtonStyle: ButtonStyle {
    let tokens: ThemeTokens
    var height: CGFloat = 34
    var fontSize: CGFloat = 13

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.display(fontSize, .semibold))
            .foregroundStyle(tokens.onAccent)
            .padding(.horizontal, 16)
            .frame(height: height)
            .background(Capsule().fill(tokens.accent.opacity(configuration.isPressed ? 0.78 : 1)))
            .shadow(color: tokens.glow.opacity(tokens.glowIntensity * 0.45), radius: 12, y: 3)
            .contentShape(Capsule())
    }
}
