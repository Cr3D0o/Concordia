import AppKit
import ElvoraCore
import SwiftUI

/// Settings → Themes, rebuilt as a visual gallery. Every card is a miniature of the launcher's
/// real hierarchy (hero, tiles, a panel and an accent) over that theme's actual background.
/// Choosing a card previews it in place; the saved theme only changes when Use this theme is
/// pressed. The grid is deliberately still a `PanelCategory` underneath, so the existing
/// controller, keyboard and back navigation keep working.
struct ThemeGalleryView: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.scale) private var scale
    @Environment(\.themeTokens) private var tokens
    @Environment(\.previewRender) private var previewRender
    @State private var hubPreview: ThemeHub.Theme?

    var body: some View {
        ZStack {
            FrostFill(opacity: 0.74)
            if previewRender {
                VStack(spacing: 0) {
                    header
                    galleryContent
                        .padding(.horizontal, 64 * scale)
                        .padding(.top, 10 * scale)
                    Spacer(minLength: 0)
                }
            } else {
                GeometryReader { proxy in
                    VStack(spacing: 0) {
                        header
                        ScrollView(.vertical, showsIndicators: false) {
                            galleryContent
                                .padding(.horizontal, 64 * scale)
                                .padding(.top, 18 * scale)
                                .padding(.bottom, 34 * scale)
                        }
                        .frame(width: proxy.size.width, height: max(120, proxy.size.height - 132 * scale - (model.themePreview != nil ? 65 * scale : 0)))
                        if model.themePreview != nil { previewBar }
                    }
                    .frame(width: proxy.size.width, height: proxy.size.height, alignment: .topLeading)
                }
            }
        }
        .screenFrost(0)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .onAppear {
            model.panelInRows = true
            if case .idle = model.hub { model.loadHub() }
        }
        .onChange(of: model.themePreview) { preview in
            if preview == nil { hubPreview = nil }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(T.text(.themes))
    }

    private var galleryContent: some View {
        VStack(alignment: .leading, spacing: 34 * scale) {
            quickLooks
            builtIns
            customThemesSection
            hub
        }
    }

    private var header: some View {
        HStack(alignment: .top, spacing: 24 * scale) {
            VStack(alignment: .leading, spacing: 8 * scale) {
                HStack(spacing: 14 * scale) {
                    Text(T.text(.themes)).font(.display(42 * scale, .light)).foregroundStyle(tokens.text)
                    Text("\(Theme.allCases.count + model.designs.count)")
                        .font(.display(13 * scale, .semibold))
                        .foregroundStyle(tokens.muted)
                        .padding(.horizontal, 9 * scale).padding(.vertical, 4 * scale)
                        .background(Capsule().fill(tokens.border.opacity(0.35)))
                }
                Text(T.text(.themeGallerySubtitle))
                    .font(.display(15 * scale)).foregroundStyle(tokens.muted)
                    .lineLimit(2)
            }
            Spacer()
            HStack(spacing: 10 * scale) {
                Button { model.chooseThemeFile() } label: {
                    Label(T.text(.themeGalleryImport), systemImage: "square.and.arrow.down")
                        .font(.display(13 * scale, .medium))
                }
                .buttonStyle(ThemePillButtonStyle(tokens: tokens))
                Button { model.backFromThemes() } label: {
                    Image(systemName: "xmark").font(.system(size: 14 * scale, weight: .semibold))
                        .frame(width: 34 * scale, height: 34 * scale)
                }
                .buttonStyle(ThemePillButtonStyle(tokens: tokens, round: true))
                .accessibilityLabel(T.text(.close))
            }
        }
        .padding(.horizontal, 64 * scale)
        .padding(.top, 52 * scale)
        .padding(.bottom, 18 * scale)
    }

    private var quickLooks: some View {
        VStack(alignment: .leading, spacing: 12 * scale) {
            sectionLabel(T.text(.themeGalleryQuickPreset), symbol: "wand.and.stars")
            HStack(spacing: 9 * scale) {
                ForEach(ThemePreset.allCases) { preset in
                    Button { model.applyPreset(preset) } label: {
                        HStack(spacing: 7 * scale) {
                            Image(systemName: preset.symbol).font(.system(size: 11 * scale, weight: .semibold))
                            Text(preset.title).font(.display(12.5 * scale, .medium))
                        }
                        .foregroundStyle(tokens.text.opacity(0.86))
                        .padding(.horizontal, 13 * scale).frame(height: 32 * scale)
                        .background(Capsule().fill(tokens.card.opacity(0.7)))
                        .overlay(Capsule().strokeBorder(tokens.border, lineWidth: 1))
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    private var builtIns: some View {
        VStack(alignment: .leading, spacing: 14 * scale) {
            HStack {
                sectionLabel(T.text(.themeGalleryBuiltIn), symbol: "square.grid.2x2")
                Spacer()
                Text(T.format(.themeBy, "Elvora"))
                    .font(.display(11 * scale, .medium)).foregroundStyle(tokens.muted)
            }
            GalleryGrid(items: Array(Theme.allCases), columns: previewRender ? 8 : 4, spacing: 20 * scale) { theme in
                    let design = theme.previewDesign
                    ThemeGalleryCard(design: design, style: theme, tokens: tokens, scale: scale,
                                     active: model.activeDesign == nil && model.preferences.theme == theme,
                                     previewing: isPreviewing(.builtin(theme)),
                                     description: theme.detail, compact: previewRender,
                                      onPreview: { hubPreview = nil; model.previewTheme(theme) })
            }
        }
    }

    private var customThemesSection: some View {
        VStack(alignment: .leading, spacing: 14 * scale) {
            HStack {
                sectionLabel(T.text(.themeGalleryCustom), symbol: "paintpalette.fill")
                Spacer()
                Button { model.chooseThemeFile() } label: {
                    Label(T.text(.themeGalleryImport), systemImage: "plus")
                        .font(.display(11.5 * scale, .medium)).foregroundStyle(tokens.muted)
                }
                .buttonStyle(.plain)
            }
            if model.designs.isEmpty {
                Text(T.text(.themeGalleryNoCustom))
                    .font(.display(14 * scale)).foregroundStyle(tokens.muted)
                    .padding(.vertical, 8 * scale)
            } else {
                GalleryGrid(items: model.designs, columns: previewRender ? 8 : 4, spacing: 20 * scale) { design in
                        VStack(spacing: 9 * scale) {
                            ThemeGalleryCard(design: design, style: Theme(rawValue: design.style) ?? .cosmic, tokens: tokens, scale: scale,
                                             active: model.activeDesign?.id == design.id,
                                             previewing: isPreviewing(.design(design)),
                                             description: design.resolvedAppearance.colors.accentMode == .gradient ? T.text(.themeGalleryDescription) : nil,
                                             compact: previewRender,
                                             onPreview: { hubPreview = nil; model.previewTheme(design) })
                            HStack(spacing: 7 * scale) {
                                galleryAction(T.text(.themeGalleryCustomize), symbol: "slider.horizontal.3") {
                                    model.activate(design)
                                    model.openStudio()
                                }
                                galleryAction(T.text(.themeGalleryDuplicate), symbol: "plus.square.on.square") {
                                    model.duplicateDesign(design)
                                }
                                galleryAction(T.text(.themeGalleryExport), symbol: "square.and.arrow.up") {
                                    _ = model.export(design)
                                }
                                galleryAction(T.text(.deleteTheme), symbol: "trash") { model.deleteDesign(design) }
                            }
                        }
                }
            }
        }
    }

    @ViewBuilder private var hub: some View {
        VStack(alignment: .leading, spacing: 14 * scale) {
            HStack {
                sectionLabel(T.text(.themesHub), symbol: "square.and.arrow.down")
                Spacer()
                Button { model.loadHub(again: true) } label: {
                    Image(systemName: "arrow.clockwise").font(.system(size: 12 * scale, weight: .semibold))
                }
                .buttonStyle(.plain).foregroundStyle(tokens.muted)
                .accessibilityLabel(T.text(.hubLoading))
            }
            switch model.hub {
            case .idle, .loading:
                Text(T.text(.hubLoading)).font(.display(14 * scale)).foregroundStyle(tokens.muted)
            case .failed:
                Button { model.loadHub(again: true) } label: {
                    Label(T.text(.hubFailed), systemImage: "arrow.clockwise").font(.display(14 * scale))
                }.buttonStyle(.plain).foregroundStyle(tokens.muted)
            case .loaded(let shared) where shared.isEmpty:
                Text(T.text(.hubEmpty)).font(.display(14 * scale)).foregroundStyle(tokens.muted)
            case .loaded(let shared):
                GalleryGrid(items: shared, columns: previewRender ? 8 : 4, spacing: 20 * scale) { theme in
                        ThemeHubGalleryCard(theme: theme, tokens: tokens, scale: scale,
                                            installed: model.designs.first { $0.id == theme.id },
                                            onInstall: { model.installFromHub(theme) },
                                            onPreview: { hubPreview = theme; model.previewTheme(theme.design) })
                }
            }
        }
    }

    private var previewBar: some View {
        HStack(spacing: 16 * scale) {
            Image(systemName: "eye.fill").foregroundStyle(tokens.accent)
            VStack(alignment: .leading, spacing: 2 * scale) {
                Text(previewName).font(.display(14 * scale, .semibold)).foregroundStyle(tokens.text)
                Text(T.text(.themeGalleryPreview)).font(.display(11.5 * scale)).foregroundStyle(tokens.muted)
            }
            Spacer()
            Button(T.text(.themeGalleryCancel)) { hubPreview = nil; model.cancelThemePreview() }
                .buttonStyle(ThemePillButtonStyle(tokens: tokens))
            Button(hubPreview == nil ? T.text(.themeGalleryApply) : T.text(.installThemeFile)) {
                if let hub = hubPreview {
                    model.installFromHub(hub)
                    hubPreview = nil
                    model.cancelThemePreview()
                } else {
                    model.applyThemePreview()
                }
            }
                .buttonStyle(ThemePrimaryButtonStyle(tokens: tokens))
        }
        .padding(.horizontal, 64 * scale)
        .padding(.vertical, 15 * scale)
        .background(.ultraThinMaterial)
        .overlay(alignment: .top) { Rectangle().fill(tokens.border).frame(height: 1) }
        .transition(.move(edge: .bottom).combined(with: .opacity))
    }

    private var previewName: String {
        guard let preview = model.themePreview else { return "" }
        switch preview {
        case .builtin(let theme): return theme.title
        case .design(let design): return design.name
        }
    }

    private func isPreviewing(_ preview: AppModel.ThemePreview) -> Bool {
        model.themePreview == preview
    }

    private func sectionLabel(_ text: String, symbol: String) -> some View {
        HStack(spacing: 8 * scale) {
            Image(systemName: symbol).font(.system(size: 11 * scale, weight: .semibold))
            Text(text).font(.display(11 * scale, .semibold)).tracking(1.35 * scale)
        }
        .foregroundStyle(tokens.muted)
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
        .buttonStyle(ThemePillButtonStyle(tokens: tokens))
        .help(title)
        .accessibilityLabel(title)
    }
}

/// The miniature component preview on a card. It uses the recipe's own colours, radii and
/// typography, so it is a small honest render rather than a coloured rectangle.
private struct ThemeGalleryCard: View {
    let design: ThemeDesign
    let style: Theme
    let tokens: ThemeTokens
    let scale: CGFloat
    let active: Bool
    let previewing: Bool
    let description: String?
    let compact: Bool
    let onPreview: () -> Void

    @State private var image: NSImage?
    @State private var hovering = false
    @Environment(\.previewRender) private var previewRender

    var body: some View {
        Button(action: onPreview) {
            VStack(alignment: .leading, spacing: 0) {
                ZStack(alignment: .topLeading) {
                    preview
                    LinearGradient(colors: style.isLight
                                   ? [.white.opacity(0.42), .clear, .white.opacity(0.18)]
                                   : [.black.opacity(0.48), .clear, .black.opacity(0.62)],
                                   startPoint: .top, endPoint: .bottom)
                    mock
                    if active || previewing {
                        HStack(spacing: 5) {
                            Image(systemName: previewing ? "eye.fill" : "checkmark")
                            Text(previewing ? T.text(.themeGalleryPreview).uppercased() : T.text(.themeGallerySelected).uppercased())
                        }
                        .font(.system(size: 8.5, weight: .bold, design: .rounded)).tracking(0.7)
                        .foregroundStyle(active ? tokens.onAccent : .white)
                        .padding(.horizontal, 8).padding(.vertical, 4)
                        .background(Capsule().fill(active ? tokens.accent : .white.opacity(0.2)))
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .trailing)
                    }
                }
                .frame(height: (compact ? 82 : 154) * scale)
                .clipShape(RoundedRectangle(cornerRadius: 13 * scale, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 13 * scale, style: .continuous)
                    .strokeBorder(previewing || active ? tokens.accent.opacity(0.9) : (hovering ? tokens.border.opacity(1.8) : tokens.border),
                                  lineWidth: previewing || active ? 2 : 1))
                VStack(alignment: .leading, spacing: 3 * scale) {
                    HStack(spacing: 7 * scale) {
                        Text(design.name).font(.display((compact ? 11 : 15) * scale, .semibold)).foregroundStyle(tokens.text).lineLimit(1)
                        Spacer(minLength: 0)
                        palette
                    }
                    Text(description ?? style.detail)
                        .font(.display((compact ? 8.5 : 11.5) * scale)).foregroundStyle(tokens.muted).lineLimit(1)
                    if !design.author.isEmpty, design.author != "Elvora" {
                        Text(T.format(.themeBy, design.author)).font(.display(10 * scale)).foregroundStyle(tokens.muted.opacity(0.8))
                    }
                }
                .padding(.top, 9 * scale)
                .padding(.horizontal, 2 * scale)
            }
        }
        .buttonStyle(.plain)
        .frame(width: compact ? 130 * scale : nil)
        .onHover { hovering = $0 }
        .task(id: "\(design.id)-\(design.version)-\(design.deep)-\(design.middle)-\(design.bright)-\(design.appearance?.background.kind.rawValue ?? "")") {
            image = ThemePreviewCache.image(for: design)
        }
        .accessibilityLabel(design.name)
        .accessibilityValue(active ? T.text(.themeActive) : (previewing ? T.text(.themeGalleryPreview) : ""))
    }

    private var preview: some View {
        Group {
            if let shown = image ?? (previewRender ? ThemePreviewCache.image(for: design) : nil) {
                Image(nsImage: shown).resizable().aspectRatio(contentMode: .fill)
            } else {
                LinearGradient(colors: [Color(rgb: design.palette.1), Color(rgb: design.palette.0)],
                               startPoint: .topLeading, endPoint: .bottomTrailing)
            }
        }
        .frame(maxWidth: .infinity)
        .frame(height: (compact ? 82 : 154) * scale)
        .clipped()
    }

    /// A tiny Elvora: wordmark, hero line, a tile strip and a glass panel, using the same
    /// hierarchy as the real home screen and this theme's component recipe.
    private var mock: some View {
        let recipe = design.resolvedAppearance
        let f: CGFloat = compact ? 0.66 : 1
        let s = scale * f
        let ink: Color = style.isLight ? .black.opacity(0.82) : .white
        let corner = CGFloat(recipe.surfaces.cornerRadius) * 0.4
        return VStack(alignment: .leading, spacing: 8 * s) {
            HStack {
                Text("ELVORA").font(.system(size: 7.5 * s, weight: .bold, design: .rounded)).tracking(1.7 * s)
                    .foregroundStyle(ink.opacity(0.72))
                Spacer()
                Circle().fill(Color(rgb: design.accentRGB)).frame(width: 5 * s, height: 5 * s)
            }
            Spacer()
            VStack(alignment: .leading, spacing: 3 * s) {
                Text("YOUR NEXT WORLD").font(.system(size: 15 * s, weight: .light, design: .rounded))
                    .foregroundStyle(ink)
                Text("Continue playing").font(.system(size: 7.5 * s, weight: .medium)).foregroundStyle(ink.opacity(0.6))
            }
            HStack(spacing: 5 * s) {
                ForEach(0..<4, id: \.self) { index in
                    RoundedRectangle(cornerRadius: corner, style: .continuous)
                        .fill(index == 0 ? Color(rgb: design.accentRGB).opacity(0.95) : ink.opacity(0.16))
                        .frame(width: 31 * s, height: 20 * s)
                        .overlay(RoundedRectangle(cornerRadius: corner, style: .continuous)
                            .strokeBorder(ink.opacity(index == 0 ? 0.65 : 0.12), lineWidth: 0.7))
                }
                Spacer()
                RoundedRectangle(cornerRadius: corner, style: .continuous)
                    .fill(Color(rgb: design.palette.0).opacity(0.64))
                    .frame(width: 52 * s, height: 20 * s)
                    .overlay(RoundedRectangle(cornerRadius: corner, style: .continuous)
                        .strokeBorder(Color(rgb: design.accentRGB).opacity(0.45), lineWidth: 0.8))
            }
        }
        .padding(12 * s)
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
    let tokens: ThemeTokens
    let scale: CGFloat
    let installed: ThemeDesign?
    let onInstall: () -> Void
    let onPreview: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8 * scale) {
            ThemeGalleryCard(design: theme.design, style: Theme(rawValue: theme.design.style) ?? .cosmic,
                             tokens: tokens, scale: scale, active: false, previewing: false,
                             description: theme.design.author, compact: false, onPreview: onPreview)
            HStack(spacing: 7 * scale) {
                Text("\(theme.design.author) · v\(theme.design.version)").font(.display(10 * scale)).foregroundStyle(tokens.muted).lineLimit(1)
                Spacer()
                let update = installed.map { $0.version < theme.design.version } ?? false
                Button(installed == nil ? T.text(.installThemeFile) : update ? "Update" : T.text(.themeGalleryPreview)) {
                    installed == nil || update ? onInstall() : onPreview()
                }
                .font(.display(10.5 * scale, .semibold))
                .buttonStyle(ThemePillButtonStyle(tokens: tokens))
            }
        }
    }
}

/// A non-lazy four-column grid. `LazyVGrid` inside a ScrollView is not laid out by the offscreen
/// preview renderer, and the gallery has only sixteen cards: an HStack row is both predictable
/// and cheap, while keeping equal card widths.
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
/// gallery of 16 themes must not allocate sixteen full-screen Metal surfaces.
@MainActor
enum ThemePreviewCache {
    private static var images: [String: NSImage] = [:]

    static func image(for design: ThemeDesign) -> NSImage? {
        let key = "\(design.id)-\(design.version)-\(design.deep)-\(design.middle)-\(design.bright)"
        if let cached = images[key] { return cached }
        let style = Theme(rawValue: design.style) ?? .cosmic
        let image = BackgroundView.still(theme: style, palette: design.palette, width: 480, height: 280, time: 210,
                                         settings: design.resolvedAppearance.background)
        if let image { images[key] = image }
        return image
    }

    static func clear() { images.removeAll() }
}

private struct ThemePillButtonStyle: ButtonStyle {
    let tokens: ThemeTokens
    var round = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(tokens.text.opacity(configuration.isPressed ? 0.65 : 0.86))
            .padding(.horizontal, round ? 0 : 13)
            .frame(width: round ? 34 : nil, height: 34)
            .background(Capsule().fill(tokens.card.opacity(configuration.isPressed ? 0.95 : 0.66)))
            .overlay(Capsule().strokeBorder(tokens.border, lineWidth: 1))
            .contentShape(Capsule())
    }
}

private struct ThemePrimaryButtonStyle: ButtonStyle {
    let tokens: ThemeTokens

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.display(13, .semibold))
            .foregroundStyle(tokens.onAccent)
            .padding(.horizontal, 16)
            .frame(height: 34)
            .background(Capsule().fill(tokens.accent.opacity(configuration.isPressed ? 0.78 : 1)))
            .shadow(color: tokens.glow.opacity(tokens.glowIntensity * 0.45), radius: 12, y: 3)
            .contentShape(Capsule())
    }
}

