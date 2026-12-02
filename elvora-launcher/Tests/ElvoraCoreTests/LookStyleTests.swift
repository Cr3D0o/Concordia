import XCTest
@testable import ElvoraCore

final class LookStyleTests: XCTestCase {
    /// What the launcher keeps of the choice: the preferences hold the look by number.
    private struct Saved: Codable, Equatable {
        var theme: LookStyle
        var name: String
    }

    /// Preferences and theme files hold the look by number: the old ones keep theirs, Glass is 3.
    func testNumbersStayPut() {
        XCTAssertEqual(LookStyle.allCases.map(\.rawValue), Array(0...15))
        XCTAssertEqual(LookStyle.cosmic.rawValue, 0)
        XCTAssertEqual(LookStyle.sunset.rawValue, 2)
        XCTAssertEqual(LookStyle.glass.rawValue, 3)
        XCTAssertEqual(LookStyle.arctic.rawValue, 15)
        XCTAssertEqual(LookStyle.allCases.filter(\.isGlass), [.glass])
    }

    func testGlassIsSavedAndComesBack() throws {
        let data = try JSONEncoder().encode(Saved(theme: .glass, name: "Robin"))
        XCTAssertEqual(String(decoding: data, as: UTF8.self).contains("\"theme\":3"), true)
        XCTAssertEqual(try JSONDecoder().decode(Saved.self, from: data), Saved(theme: .glass, name: "Robin"))
    }

    /// A number from a newer launcher is Cosmic, and the rest of the settings are kept.
    func testAnUnknownLookIsCosmicNotLostSettings() throws {
        let saved = try JSONDecoder().decode(Saved.self, from: Data(##"{"theme":42,"name":"Robin"}"##.utf8))
        XCTAssertEqual(saved, Saved(theme: .cosmic, name: "Robin"))
        XCTAssertEqual(LookStyle.style(-1), .cosmic)
        XCTAssertEqual(LookStyle.style(3), .glass)
    }

    /// A theme made in the Studio on Glass keeps Glass as its background.
    func testAStudioThemeCanBeGlass() throws {
        let (deep, middle, bright) = LookStyle.glass.palette
        var design = ThemeDesign(name: "Frost", author: "Credo", style: LookStyle.glass.rawValue,
                                 deep: ThemeDesign.hex(deep), middle: ThemeDesign.hex(middle), bright: ThemeDesign.hex(bright), accent: "#8AD8FF")
        XCTAssertEqual(design.deep, "#04101C")
        XCTAssertEqual(design.middle, "#1C4F73")
        XCTAssertEqual(design.bright, "#CFEFFF")
        var knobs = ThemeKnobs(design)
        knobs.hue += 10
        knobs.apply(to: &design)
        let back = try JSONDecoder().decode(ThemeDesign.self, from: JSONEncoder().encode(design))
        XCTAssertEqual(LookStyle.style(back.style), .glass)
    }

    func testHowGlassIsDrawn() {
        XCTAssertEqual(GlassRendering.choose(reduceTransparency: false, liquidAvailable: true, offscreen: false), .liquid)
        XCTAssertEqual(GlassRendering.choose(reduceTransparency: false, liquidAvailable: false, offscreen: false), .frosted)
        // Liquid Glass draws nothing offscreen, so the previews get the drawn frost.
        XCTAssertEqual(GlassRendering.choose(reduceTransparency: false, liquidAvailable: true, offscreen: true), .frosted)
        XCTAssertEqual(GlassRendering.choose(reduceTransparency: true, liquidAvailable: true, offscreen: false), .solid)
        XCTAssertEqual(GlassRendering.choose(reduceTransparency: true, liquidAvailable: false, offscreen: true), .solid)
    }

    // MARK: The appearance recipe

    /// A theme file written before recipes existed keeps its five colours and gains sensible,
    /// theme-matched component tokens rather than a blue default from another theme.
    func testAnOldThemeFileGainsThemeMatchedDefaults() throws {
        let old = Data(##"{"id":"old","name":"Old","author":"Robin","version":1,"style":1,"deep":"#00120E","middle":"#063D33","bright":"#B8FFE8","accent":"#65F2C4"}"##.utf8)
        let design = try JSONDecoder().decode(ThemeDesign.self, from: old)
        XCTAssertNil(design.appearance)
        let appearance = design.resolvedAppearance
        XCTAssertEqual(appearance.colors.accentMode, .theme)
        XCTAssertEqual(appearance.surfaces.style, .soft)
        XCTAssertEqual(appearance.background.kind, .theme)
        XCTAssertTrue(ThemeDesign.validHex(appearance.colors.text))
        XCTAssertGreaterThanOrEqual(appearance.surfaces.borderWidth, 0)
    }

    /// Hostile numbers and colours are clamped or replaced; no NaN, infinity, path or command
    /// survives into the renderer.
    func testARecipeIsValidatedAndClamped() {
        var design = ThemeDesign(name: "Test", author: "QA", style: 15, deep: "not a colour", middle: "#000000", bright: "#FFFFFF", accent: "#00FFAA")
        let hostile = ThemeAppearance(
            version: 99,
            colors: ThemeColors(secondaryAccent: "../../etc/passwd", surface: "#000000", card: "#111111", border: "zzzzzz",
                                text: "#FFFFFF", muted: "#888888", glow: "#00FFAA", selection: "#FFFFFF", accentMode: .gradient),
            background: ThemeBackgroundSettings(kind: .abstract, brightness: .infinity, saturation: -10, blur: 999,
                                                opacity: -1, animationSpeed: 999, intensity: .nan, vignette: 20,
                                                gradientAngle: -720, particleDensity: 8, contrastOverlay: 4),
            effects: ThemeEffectSettings(preset: .expressive, glow: 8, blur: -2, transparency: 3, shadow: .infinity, border: 9, depth: -4),
            surfaces: ThemeSurfaceSettings(style: .outlined, cornerRadius: 800, panelOpacity: -3, cardOpacity: 4,
                                           borderWidth: 99, borderOpacity: 8, shadow: -1),
            layout: ThemeLayoutSettings(density: .spacious, tileScale: 99, spacing: -2, heroScale: 50, metadata: true, titles: true, heroInfo: true),
            typography: ThemeTypographySettings(scale: 9, titleScale: -2, metadataScale: 50, face: .rounded, weight: .semibold, contrast: 20),
            motion: ThemeMotionSettings(preset: .fluid, enabled: true, intensity: 99, speed: -1, hover: 20, background: 9))
        design.appearance = hostile
        let clean = design.normalized()
        let a = clean.resolvedAppearance
        XCTAssertEqual(a.version, ThemeDesign.currentVersion)
        XCTAssertTrue(ThemeDesign.validHex(a.colors.secondaryAccent))
        XCTAssertTrue(ThemeDesign.validHex(a.colors.border))
        XCTAssertTrue(a.background.brightness.isFinite)
        XCTAssertTrue(a.background.intensity.isFinite)
        XCTAssertTrue((0.4...1.6).contains(a.background.brightness))
        XCTAssertEqual(a.background.blur, 30)
        XCTAssertEqual(a.surfaces.cornerRadius, 32)
        XCTAssertEqual(a.surfaces.borderWidth, 3)
        XCTAssertEqual(a.layout.tileScale, 1.35)
        XCTAssertEqual(a.layout.spacing, 0.75)
        XCTAssertEqual(a.typography.scale, 1.3)
        XCTAssertEqual(a.typography.titleScale, 0.85)
        XCTAssertEqual(a.motion.intensity, 1.5)
        XCTAssertEqual(clean.style, LookStyle.arctic.rawValue)
    }

    /// Arctic is the frosted-pine look: a desaturated midnight-forest palette, near-black
    /// glass surfaces and a pale ice-blue selection.
    func testArcticKeepsItsMidnightPineRecipe() {
        let (deep, middle, bright) = LookStyle.arctic.palette
        XCTAssertEqual(ThemeDesign.hex(deep), "#060D12")
        XCTAssertEqual(ThemeDesign.hex(middle), "#152833")
        XCTAssertEqual(ThemeDesign.hex(bright), "#BCDFEA")
        let defaults = ThemeAppearance.defaults(for: .arctic)
        XCTAssertEqual(defaults.surfaces.style, .frosted)
        XCTAssertEqual(defaults.surfaces.cornerRadius, 20)
        XCTAssertEqual(defaults.surfaces.panelOpacity, 0.82)
        XCTAssertEqual(defaults.surfaces.cardOpacity, 0.82)
        XCTAssertEqual(defaults.colors.selection, "#8FD3E8")
        XCTAssertEqual(defaults.colors.surface, "#0A1318")
        XCTAssertEqual(defaults.background.saturation, 0.72, accuracy: 0.0001)
        XCTAssertEqual(defaults.motion.preset, .subtle)

        // The theme's own bright tone (#BCDFEA) is the brightest tint the background uses (stars
        // are isolated pixels), and muted metadata is drawn at 72 % over the translucent surface
        // (ThemeTokens), so the composite, not the opaque colour, has to keep WCAG AA.
        let backdrop = LookStyle.arctic.palette.2
        let muted = ThemeDesign.rgb(defaults.colors.muted)!
        func composited(_ colour: SIMD3<Float>, at opacity: Double) -> SIMD3<Float> {
            colour * Float(opacity) + backdrop * Float(1 - opacity)
        }
        for (surface, opacity) in [
            (ThemeDesign.rgb(defaults.colors.surface)!, defaults.surfaces.panelOpacity),
            (ThemeDesign.rgb(defaults.colors.card)!, defaults.surfaces.cardOpacity),
        ] {
            let plate = composited(surface, at: opacity)
            let ink = muted * 0.72 + plate * 0.28
            XCTAssertGreaterThanOrEqual(ThemeDesign.contrast(ink, plate), 4.5, "muted metadata at \(opacity)")
        }
    }

    func testEveryBuiltInHasADistinctPaletteAndReadableSurfaceText() {
        var seen: Set<String> = []
        for style in LookStyle.allCases {
            let appearance = ThemeAppearance.defaults(for: style)
            let (deep, middle, bright) = style.palette
            let key = [ThemeDesign.hex(deep), ThemeDesign.hex(middle), ThemeDesign.hex(bright)].joined()
            XCTAssertTrue(seen.insert(key).inserted, "duplicate palette for \(style)")
            let text = ThemeDesign.rgb(appearance.colors.text)!
            let surface = ThemeDesign.rgb(appearance.colors.surface)!
            XCTAssertGreaterThanOrEqual(ThemeDesign.contrast(text, surface), 4.5, "text on \(style)'s surface")
            XCTAssertGreaterThanOrEqual(ThemeDesign.contrast(bright, deep), 3, "accent on \(style)'s backdrop")
        }
    }

    // MARK: Contrast (WCAG 2.1 AA: 4.5:1 for text, 3:1 for large text)

    typealias RGB = GlassRecipe.RGB
    let white = RGB(1, 1, 1)
    /// Key art can be anything: the brightest pixels are the worst case for white text.
    let backdrops = [RGB(1, 1, 1), RGB(1, 1, 0), RGB(0, 1, 1), RGB(1, 0.4, 0.3), RGB(0.5, 0.5, 0.5), RGB(0, 0, 0)]

    func testTheArithmeticIsWCAGs() {
        XCTAssertEqual(GlassRecipe.contrast(white, RGB(0, 0, 0)), 21, accuracy: 0.01)
        XCTAssertEqual(GlassRecipe.contrast(white, white), 1, accuracy: 0.0001)
        XCTAssertEqual(GlassRecipe.luminance(RGB(0.5, 0.5, 0.5)), 0.214, accuracy: 0.001)
    }

    func testWhiteTextReadsOnEveryGlassSurface() {
        for backdrop in backdrops {
            let surface = GlassRecipe.surface(over: backdrop)
            XCTAssertGreaterThanOrEqual(GlassRecipe.contrast(white, surface), 4.5, "surface over \(backdrop)")
            // The card dropping in over a game, over any frame of it.
            let banner = GlassRecipe.over(white, GlassRecipe.sheenOpacity, GlassRecipe.over(GlassRecipe.surfaceBase, GlassRecipe.bannerOpacity, backdrop))
            XCTAssertGreaterThanOrEqual(GlassRecipe.contrast(white, banner), 4.5, "banner over \(backdrop)")
            // A full-screen panel's frost.
            let screen = GlassRecipe.over(GlassRecipe.scrim, GlassRecipe.screenOpacity, backdrop)
            XCTAssertGreaterThanOrEqual(GlassRecipe.contrast(white, screen), 4.5, "panel over \(backdrop)")
        }
    }

    /// The game's big title sits on the key art itself, under the scrim and the left-hand gradient.
    func testTheHeroTitleReadsOnTheKeyArt() {
        for backdrop in backdrops {
            let behind = GlassRecipe.over(GlassRecipe.scrim, 0.5, GlassRecipe.over(GlassRecipe.scrim, GlassRecipe.scrimOpacity, backdrop))
            XCTAssertGreaterThanOrEqual(GlassRecipe.contrast(white, behind), 4.5, "title over \(backdrop)")
        }
    }

    func testInkReadsOnTheFocusedChip() {
        for backdrop in backdrops {
            XCTAssertGreaterThanOrEqual(GlassRecipe.contrast(GlassRecipe.ink, GlassRecipe.chip(over: backdrop)), 7, "chip over \(backdrop)")
        }
    }

    func testSolidSurfacesForReduceTransparency() {
        XCTAssertGreaterThanOrEqual(GlassRecipe.contrast(white, GlassRecipe.solid), 7)
    }

    /// Light accents (Ice, White) take dark ink on their badges; the darker ones keep white.
    func testInkOnAccents() {
        XCTAssertTrue(GlassRecipe.prefersDarkInk(on: RGB(0.54, 0.85, 1.0)))
        XCTAssertTrue(GlassRecipe.prefersDarkInk(on: RGB(0.94, 0.94, 0.94)))
        XCTAssertFalse(GlassRecipe.prefersDarkInk(on: RGB(0.2, 0.3, 0.8)))
        XCTAssertFalse(GlassRecipe.prefersDarkInk(on: RGB(0.6, 0.1, 0.2)))
    }

    // MARK: The see-through window

    /// Glass opens the window onto the desktop; Reduce Transparency, the slider at 0 % and every
    /// other look keep it opaque.
    func testOnlyGlassLetsTheDesktopThrough() {
        XCTAssertEqual(GlassWindowRecipe.make(glass: true, reduceTransparency: false, transparency: nil).translucent, true)
        XCTAssertEqual(GlassWindowRecipe.make(glass: true, reduceTransparency: true, transparency: nil), .opaque)
        XCTAssertEqual(GlassWindowRecipe.make(glass: true, reduceTransparency: false, transparency: 0), .opaque)
        XCTAssertEqual(GlassWindowRecipe.make(glass: false, reduceTransparency: false, transparency: 100), .opaque)
        XCTAssertEqual(GlassWindowRecipe.make(glass: true, reduceTransparency: false, transparency: nil).tint,
                       GlassWindowRecipe.tint(transparency: GlassWindowRecipe.defaultTransparency))
    }

    /// The slider runs from a solid pane down to a breath of navy: the wallpaper glows through.
    func testTheTintRunsFromSolidToAlmostClear() {
        XCTAssertEqual(GlassWindowRecipe.tint(transparency: 0), 1, accuracy: 0.0001)
        XCTAssertEqual(GlassWindowRecipe.tint(transparency: 100), GlassWindowRecipe.minimumTint, accuracy: 0.0001)
        XCTAssertEqual(GlassWindowRecipe.tint(transparency: 250), GlassWindowRecipe.minimumTint, accuracy: 0.0001)
        XCTAssertGreaterThan(GlassWindowRecipe.tint(transparency: 40), GlassWindowRecipe.tint(transparency: 60))
        // By default most of the desktop's light comes through.
        XCTAssertLessThan(GlassWindowRecipe.tint(transparency: GlassWindowRecipe.defaultTransparency), 0.15)
    }

    /// Text sits on plates (a soft plate behind bare text, the cards' and buttons' glass): over
    /// whatever is behind the window (a white page, a snowy or a dark wallpaper) and at every
    /// slider step it reads, counting nothing for the window's tint or the blur.
    func testTextReadsOnItsPlatesOverAnyDesktop() {
        XCTAssertEqual(GlassWindowRecipe.plateFloor, 0.57)
        XCTAssertGreaterThanOrEqual(GlassWindowRecipe.plateOpacity, GlassWindowRecipe.plateFloor)
        for transparency in stride(from: 0, through: 100, by: 10) {
            let tint = GlassWindowRecipe.tint(transparency: transparency)
            for backdrop in backdrops {
                let desktop = GlassRecipe.over(GlassRecipe.scrim, tint, backdrop)
                for plate in [GlassRecipe.over(GlassRecipe.scrim, GlassWindowRecipe.plateFloor, desktop), GlassRecipe.plateSurface(over: desktop)] {
                    XCTAssertGreaterThanOrEqual(GlassRecipe.contrast(white, plate), 4.5, "white at \(transparency) % over \(backdrop)")
                    XCTAssertGreaterThanOrEqual(GlassRecipe.contrast(GlassRecipe.over(white, 0.7, plate), plate), 3, "70 % white at \(transparency) % over \(backdrop)")
                }
                XCTAssertGreaterThanOrEqual(GlassRecipe.contrast(GlassRecipe.ink, GlassRecipe.chip(over: desktop)), 7)
            }
        }
        // The plate does it alone: over white with no tint at all.
        let bare = GlassRecipe.over(GlassRecipe.scrim, GlassWindowRecipe.plateFloor, white)
        XCTAssertGreaterThanOrEqual(GlassRecipe.contrast(white, bare), 4.5)
    }

    /// The desktop picture is read only where macOS asks no permission for it.
    func testTheWallpaperIsReadOnlyWithoutAPrompt() {
        let home = URL(fileURLWithPath: "/Users/robin")
        XCTAssertTrue(GlassWindowRecipe.mayReadWallpaper(URL(fileURLWithPath: "/System/Library/CoreServices/DefaultDesktop.heic"), home: home))
        XCTAssertTrue(GlassWindowRecipe.mayReadWallpaper(URL(fileURLWithPath: "/System/Library/Desktop Pictures/Sequoia.heic"), home: home))
        XCTAssertTrue(GlassWindowRecipe.mayReadWallpaper(URL(fileURLWithPath: "/Users/robin/Pictures/lake.jpg"), home: home))
        XCTAssertTrue(GlassWindowRecipe.mayReadWallpaper(URL(fileURLWithPath: "/Users/robin/Desktopper/lake.jpg"), home: home))
        XCTAssertFalse(GlassWindowRecipe.mayReadWallpaper(URL(fileURLWithPath: "/Users/robin/Desktop/lake.jpg"), home: home))
        XCTAssertFalse(GlassWindowRecipe.mayReadWallpaper(URL(fileURLWithPath: "/Users/robin/Downloads/a/b.png"), home: home))
        XCTAssertFalse(GlassWindowRecipe.mayReadWallpaper(URL(fileURLWithPath: "/Users/robin/Library/Mobile Documents/com~apple~CloudDocs/x.heic"), home: home))
        XCTAssertFalse(GlassWindowRecipe.mayReadWallpaper(URL(fileURLWithPath: "/Volumes/USB/x.jpg"), home: home))
        XCTAssertFalse(GlassWindowRecipe.mayReadWallpaper(URL(string: "https://example.com/x.jpg")!, home: home))
    }
}
