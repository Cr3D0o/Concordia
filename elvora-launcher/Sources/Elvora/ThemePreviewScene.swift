import AppKit
import ElvoraCore
import SwiftUI

/// A miniature of the real home screen, drawn with one theme's own component recipe. The gallery
/// cards and the chooser's hero both use it, so a preview is the same hierarchy, surfaces, type,
/// platform and background grade the launcher draws after the theme is applied — only smaller.
struct ThemePreviewScene: View {
    let design: ThemeDesign
    let style: Theme
    let game: Game?
    var sizeText: String? = nil
    var backgroundURL: URL? = nil
    var artworkURL: URL? = nil

    @Environment(\.previewRender) private var previewRender
    @Environment(\.mockDesktop) private var mockDesktop
    @ObservedObject private var artworkCache = Artwork.shared
    @State private var image: NSImage?
    @State private var photo: NSImage?

    var body: some View {
        GeometryReader { proxy in
            let s = proxy.size.width / 720
            let tokens = ThemeTokens(design: design, style: style, reduceMotion: true)
            let gap = max(0.65, min(1.5, tokens.spacing))
            let tileScale = max(0.75, min(1.25, tokens.tileScale))
            let heroScale = max(0.8, min(1.25, tokens.heroScale))
            ZStack(alignment: .topLeading) {
                backdrop
                keyArt
                scrim
                VStack(alignment: .leading, spacing: 0) {
                    topBar(tokens, s)
                    tileRow(tokens, s, gap: gap, tileScale: tileScale)
                        .padding(.top, 18 * s * gap)
                    Spacer(minLength: 8 * s)
                    if tokens.showHeroInfo {
                        hero(tokens, s, gap: gap, heroScale: heroScale)
                        if tokens.showMetadata {
                            Spacer().frame(height: 11 * s * gap)
                            infoCards(tokens, s, gap: gap)
                        }
                    }
                    Spacer().frame(height: 8 * s)
                    hints(tokens, s)
                }
                .padding(24 * s)
            }
            .frame(width: proxy.size.width, height: proxy.size.height)
            .clipped()
        }
        .task(id: backgroundURL) {
            guard let url = backgroundURL, !design.backgroundIsVideo else { photo = nil; return }
            photo = NSImage(contentsOf: url)
        }
        .task(id: ThemePreviewCache.key(for: design)) {
            image = ThemePreviewCache.image(for: design)
        }
        .accessibilityHidden(true)
    }

    private var isXbox: Bool { game?.executable == .xbox }
    private var platform: String { isXbox ? T.text(.xboxTitle) : "PS5" }

    @ViewBuilder private var backdrop: some View {
        if style.isGlass, let shown = mockDesktop ?? artworkCache.frosted(GlassWindowState.shared.wallpaper) {
            // The applied Glass home is the desktop seen through the window. A card cannot see
            // through the chooser, so it stands in the same desktop picture, frost included.
            Image(nsImage: shown)
                .resizable()
                .aspectRatio(contentMode: .fill)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .clipped()
        } else if let url = backgroundURL, !design.backgroundIsVideo,
           let shown = photo ?? (previewRender ? NSImage(contentsOf: url) : nil) {
            Image(nsImage: shown)
                .resizable()
                .aspectRatio(contentMode: .fill)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .clipped()
        } else if let shown = image ?? (previewRender ? ThemePreviewCache.image(for: design) : nil) {
            Image(nsImage: shown)
                .resizable()
                .aspectRatio(contentMode: .fill)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .clipped()
        } else {
            LinearGradient(colors: [Color(rgb: design.palette.0), Color(rgb: design.palette.2)],
                           startPoint: .topLeading, endPoint: .bottomTrailing)
        }
    }

    /// The selected game's key art, when the home is set to show it. The real Backdrop lays it
    /// over the theme; the card does the same, else a library with art would apply differently
    /// from the card that was chosen.
    @ViewBuilder private var keyArt: some View {
        if let artworkURL {
            ZStack {
                ArtworkImage(url: artworkURL, maxPixels: 720)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .clipped()
                LinearGradient(stops: [.init(color: .black.opacity(0.70), location: 0),
                                       .init(color: .black.opacity(0.18), location: 0.48),
                                       .init(color: .clear, location: 0.8)],
                               startPoint: .leading, endPoint: .trailing)
                LinearGradient(stops: [.init(color: .black.opacity(0.4), location: 0),
                                       .init(color: .clear, location: 0.32),
                                       .init(color: .black.opacity(0.68), location: 1)],
                               startPoint: .top, endPoint: .bottom)
            }
            .allowsHitTesting(false)
        }
    }

    /// The home's own legibility smoking: darker at the left and under the words, clear where the
    /// theme's background should read.
    private var scrim: some View {
        ZStack {
            LinearGradient(stops: [.init(color: .black.opacity(0.62), location: 0),
                                   .init(color: .black.opacity(0.18), location: 0.52),
                                   .init(color: .clear, location: 0.86)],
                           startPoint: .leading, endPoint: .trailing)
            LinearGradient(stops: [.init(color: .clear, location: 0.32),
                                   .init(color: .black.opacity(0.34), location: 0.74),
                                   .init(color: .black.opacity(0.74), location: 1)],
                           startPoint: .top, endPoint: .bottom)
        }
        .allowsHitTesting(false)
    }

    private func topBar(_ tokens: ThemeTokens, _ s: CGFloat) -> some View {
        HStack(spacing: 10 * s) {
            Text(T.text(.games))
                .font(.system(size: 17 * s, weight: .semibold, design: tokens.fontDesign))
                .foregroundStyle(tokens.text)
            Spacer(minLength: 0)
            Image(systemName: "square.grid.3x3.fill")
            Image(systemName: "gearshape.fill")
            ZStack {
                Circle().fill(tokens.card)
                Image(systemName: "person.fill").font(.system(size: 8 * s, weight: .semibold))
                    .foregroundStyle(tokens.text.opacity(0.85))
            }
            .frame(width: 20 * s, height: 20 * s)
            .overlay(Circle().strokeBorder(tokens.border, lineWidth: 0.6 * s))
        }
        .font(.system(size: 11 * s, weight: .semibold))
        .foregroundStyle(tokens.text.opacity(0.82))
    }

    private func tileRow(_ tokens: ThemeTokens, _ s: CGFloat, gap: CGFloat, tileScale: CGFloat) -> some View {
        let side = 90 * s * tileScale
        let small = 38 * s * tileScale
        return HStack(alignment: .top, spacing: 9 * s * gap) {
            selectedTile(tokens, s, side: side)
            if tokens.showTitles {
                VStack(alignment: .leading, spacing: 2 * s) {
                    Text(game?.name ?? T.text(.games))
                        .font(.system(size: 14 * s, weight: .medium, design: tokens.fontDesign))
                        .foregroundStyle(tokens.text)
                        .lineLimit(2)
                        .minimumScaleFactor(0.7)
                    if game != nil {
                        Text(platform)
                            .font(.system(size: 6.5 * s, weight: .semibold))
                            .tracking(0.7 * s)
                            .foregroundStyle(tokens.muted)
                    }
                }
                .frame(width: 150 * s, height: side, alignment: .bottomLeading)
            }
            ForEach(0..<3, id: \.self) { _ in
                RoundedRectangle(cornerRadius: 9 * s * tileScale, style: .continuous)
                    .fill(tokens.card.opacity(0.78))
                    .frame(width: small, height: small)
                    .overlay(Image(systemName: "gamecontroller.fill")
                        .font(.system(size: 12 * s * tileScale))
                        .foregroundStyle(tokens.text.opacity(0.38)))
                    .overlay(RoundedRectangle(cornerRadius: 9 * s * tileScale, style: .continuous)
                        .strokeBorder(tokens.border, lineWidth: 0.7 * s))
            }
            Spacer(minLength: 0)
        }
    }

    private func selectedTile(_ tokens: ThemeTokens, _ s: CGFloat, side: CGFloat) -> some View {
        let radius = side * 0.12
        return ZStack {
            RoundedRectangle(cornerRadius: radius, style: .continuous)
                .fill(tokens.card.opacity(0.9))
            Image(systemName: "gamecontroller.fill")
                .font(.system(size: 25 * s))
                .foregroundStyle(tokens.text.opacity(0.32))
            if let icon = game?.icon {
                ArtworkImage(url: icon, maxPixels: 320)
                    .frame(width: side, height: side)
                    .clipped()
            }
            if isXbox {
                ZStack {
                    Circle().fill(Color.black.opacity(0.55))
                    Image(systemName: "xbox.logo")
                        .font(.system(size: 10 * s, weight: .semibold))
                        .foregroundStyle(.white)
                }
                .frame(width: 20 * s, height: 20 * s)
                .padding(5 * s)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
            }
        }
        .frame(width: side, height: side)
        .clipShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: radius, style: .continuous)
            .strokeBorder(tokens.border, lineWidth: max(0.7, tokens.borderWidth * s)))
        .shadow(color: .black.opacity(0.45 * tokens.shadow), radius: 8 * s, y: 5 * s)
    }

    private func hero(_ tokens: ThemeTokens, _ s: CGFloat, gap: CGFloat, heroScale: CGFloat) -> some View {
        VStack(alignment: .leading, spacing: 9 * s * gap) {
            Text(game?.name ?? T.text(.games))
                .font(.system(size: 38 * s * heroScale * tokens.titleScale, weight: .light, design: tokens.fontDesign))
                .foregroundStyle(tokens.text)
                .lineLimit(1)
                .minimumScaleFactor(0.5)
                .shadow(color: .black.opacity(0.35), radius: 8 * s)
            HStack(spacing: 8 * s * gap) {
                HStack(spacing: 4 * s) {
                    Image(systemName: isXbox ? "xbox.logo" : "play.fill")
                        .font(.system(size: 8 * s, weight: .bold))
                    Text(isXbox ? T.text(.xboxTitle) : T.text(.play))
                        .font(.system(size: 9.5 * s, weight: .semibold, design: tokens.fontDesign))
                }
                .foregroundStyle(tokens.onAccent)
                .padding(.horizontal, 14 * s)
                .frame(height: 27 * s)
                .background(Capsule().fill(tokens.accent))
                HStack(spacing: 3 * s) {
                    Circle().fill(tokens.text.opacity(0.8)).frame(width: 2.5 * s, height: 2.5 * s)
                    Circle().fill(tokens.text.opacity(0.8)).frame(width: 2.5 * s, height: 2.5 * s)
                    Circle().fill(tokens.text.opacity(0.8)).frame(width: 2.5 * s, height: 2.5 * s)
                }
                .frame(width: 30 * s, height: 27 * s)
                .background(Capsule().fill(tokens.card.opacity(0.82)))
                .overlay(Capsule().strokeBorder(tokens.border, lineWidth: 0.7 * s))
            }
        }
    }

    private func infoCards(_ tokens: ThemeTokens, _ s: CGFloat, gap: CGFloat) -> some View {
        HStack(spacing: 8 * s * gap) {
            infoCard(T.text(.status), "circle.dashed", platform, tokens, s)
            infoCard(T.text(.size), "internaldrive", sizeText ?? "—", tokens, s)
            infoCard(T.text(.titleID), "number", game?.titleID ?? "—", tokens, s)
            infoCard(T.text(.version), "tag", game?.version ?? "—", tokens, s)
        }
    }

    private func infoCard(_ title: String, _ symbol: String, _ value: String,
                          _ tokens: ThemeTokens, _ s: CGFloat) -> some View {
        VStack(alignment: .leading, spacing: 3 * s) {
            HStack(spacing: 4 * s) {
                Image(systemName: symbol).font(.system(size: 6.5 * s, weight: .semibold))
                Text(title)
                    .font(.system(size: 6.5 * s, weight: .semibold))
                    .textCase(.uppercase)
                    .tracking(0.4 * s)
            }
            .foregroundStyle(tokens.muted)
            Text(value)
                .font(.system(size: 10.5 * s, weight: .semibold, design: tokens.fontDesign))
                .foregroundStyle(tokens.text)
                .lineLimit(1)
                .minimumScaleFactor(0.55)
        }
        .padding(.horizontal, 9 * s)
        .padding(.vertical, 8 * s)
        .frame(width: 150 * s, height: 48 * s, alignment: .topLeading)
        .background(RoundedRectangle(cornerRadius: 16 * s, style: .continuous).fill(tokens.card))
        .overlay(RoundedRectangle(cornerRadius: 16 * s, style: .continuous)
            .strokeBorder(tokens.border, lineWidth: max(0.6, tokens.borderWidth * s)))
    }

    private func hints(_ tokens: ThemeTokens, _ s: CGFloat) -> some View {
        HStack(spacing: 10 * s) {
            hint("xmark", T.text(.close), tokens, s)
            hint("play.fill", T.text(.play), tokens, s)
            Spacer(minLength: 0)
        }
    }

    private func hint(_ symbol: String, _ title: String, _ tokens: ThemeTokens, _ s: CGFloat) -> some View {
        HStack(spacing: 4 * s) {
            ZStack {
                Circle().fill(tokens.card.opacity(0.9))
                Image(systemName: symbol).font(.system(size: 5.5 * s, weight: .bold))
            }
            .frame(width: 11 * s, height: 11 * s)
            .overlay(Circle().strokeBorder(tokens.border, lineWidth: 0.5 * s))
            Text(title).font(.system(size: 6.5 * s, weight: .medium))
        }
        .foregroundStyle(tokens.muted)
    }
}
