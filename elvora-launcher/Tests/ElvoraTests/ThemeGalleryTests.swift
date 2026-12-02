@testable import Elvora
import AppKit
import ElvoraCore
import SwiftUI
import XCTest

@MainActor
final class ThemeGalleryTests: XCTestCase {
    /// A built-in's card scene and the home screen after applying it must resolve to the same
    /// component tokens. If they drift, the gallery is previewing a theme nobody can apply.
    func testBuiltInPreviewsUseTheAppliedRecipe() {
        for theme in Theme.allCases {
            let preview = ThemeTokens(design: theme.previewDesign, style: theme, reduceMotion: true)
            let applied = ThemeTokens(design: nil, style: theme, reduceMotion: true)
            XCTAssertEqual(signature(preview), signature(applied),
                           "\(theme.title) previews a different recipe than it applies")
        }
    }

    /// Whiteout's bright field used to leave the fixed muted captions at roughly half black and
    /// below AA. Pin the stronger light-theme scrim and the ratio it produces.
    func testGalleryCaptionsReadOnWhiteout() {
        let alpha = GalleryScrim.effective(light: true)
        XCTAssertGreaterThan(alpha, GalleryScrim.effective(light: false),
                             "a light theme needs more smoking than a dark one")
        guard let background = NSColor(white: 1 - alpha, alpha: 1).usingColorSpace(.sRGB),
              let text = NSColor(ThemeTokens.gallery.muted).usingColorSpace(.sRGB) else {
            return XCTFail("the gallery muted colour does not resolve")
        }
        let ratio = (max(luminance(text), luminance(background)) + 0.05)
            / (min(luminance(text), luminance(background)) + 0.05)
        XCTAssertGreaterThanOrEqual(ratio, 4.5, "gallery captions over Whiteout are \(ratio):1")
    }

    func testPreviewCacheKeyTracksTheWholeBackground() {
        var design = ThemeDesign(id: "cache-test", name: "Cache Test", author: "Elvora", style: 0,
                                 deep: "#05060A", middle: "#203040", bright: "#CFE8F2", accent: "#8FD3E8")
        let base = ThemePreviewCache.key(for: design)
        XCTAssertEqual(base, ThemePreviewCache.key(for: design), "an unchanged theme must reuse its still")

        var appearance = design.resolvedAppearance
        appearance.background.brightness = 0.61
        design.appearance = appearance
        XCTAssertNotEqual(ThemePreviewCache.key(for: design), base,
                          "a background grade change must not reuse the old still")

        var recoloured = design
        recoloured.bright = "#FFFFFF"
        XCTAssertNotEqual(ThemePreviewCache.key(for: recoloured), ThemePreviewCache.key(for: design),
                          "a palette change must not reuse the old still")

        var otherKind = design
        var kindAppearance = otherKind.resolvedAppearance
        kindAppearance.background.kind = .gradient
        otherKind.appearance = kindAppearance
        XCTAssertNotEqual(ThemePreviewCache.key(for: otherKind), ThemePreviewCache.key(for: design),
                          "a background family change must not reuse the old still")
    }

    private func luminance(_ color: NSColor) -> Double {
        func linear(_ value: CGFloat) -> Double {
            let value = Double(value)
            return value <= 0.03928 ? value / 12.92 : pow((value + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * linear(color.redComponent) + 0.7152 * linear(color.greenComponent) + 0.0722 * linear(color.blueComponent)
    }

    /// ThemeTokens is Equatable, but SwiftUI Colors in different colour spaces can print the same
    /// and still compare unequal. Compare what the screen actually resolves.
    private func signature(_ tokens: ThemeTokens) -> String {
        func colour(_ color: Color) -> String {
            guard let resolved = NSColor(color).usingColorSpace(.sRGB) else { return "unresolvable" }
            // Compare the 8-bit colour the screen shows. A preview design stores its accent as
            // hex while the applied token keeps the source colour as floats; the two can differ
            // by one 255th without being a visible mismatch.
            func byte(_ component: CGFloat) -> Int { Int((component * 255).rounded()) }
            return "\(byte(resolved.redComponent))/\(byte(resolved.greenComponent))/\(byte(resolved.blueComponent))/\(byte(resolved.alphaComponent))"
        }
        return [
            colour(tokens.text), colour(tokens.muted), colour(tokens.surface), colour(tokens.card),
            colour(tokens.border), colour(tokens.glow), colour(tokens.selection), colour(tokens.accent),
            colour(tokens.secondaryAccent),
            "\(tokens.isLight)", "\(tokens.cornerRadius)", "\(tokens.spacing)", "\(tokens.tileScale)",
            "\(tokens.heroScale)", "\(tokens.showMetadata)", "\(tokens.showTitles)", "\(tokens.showHeroInfo)",
            "\(tokens.surfaceOpacity)", "\(tokens.borderWidth)", "\(tokens.borderOpacity)",
            "\(tokens.glowIntensity)", "\(tokens.shadow)", "\(tokens.titleScale)", "\(tokens.textScale)",
            "\(tokens.metadataScale)", "\(tokens.face)", "\(tokens.reduceMotion)", "\(tokens.motionIntensity)",
        ].joined(separator: "|")
    }
}
