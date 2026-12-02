import Foundation

/// How the two accents work together.
public enum ThemeAccentMode: String, Codable, CaseIterable, Sendable {
    case theme, single, dual, gradient

    public init(from decoder: Decoder) throws {
        self = ThemeAccentMode(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .theme
    }
}

public enum ThemeBackgroundKind: String, Codable, CaseIterable, Sendable {
    case theme, solid, gradient, animatedGradient, atmosphere, aurora, particles, abstract
}

public enum ThemeEffectPreset: String, Codable, CaseIterable, Sendable {
    case none, subtle, balanced, expressive

    public var glow: Double {
        switch self {
        case .none: return 0
        case .subtle: return 0.22
        case .balanced: return 0.45
        case .expressive: return 0.72
        }
    }

    public var blur: Double {
        switch self {
        case .none: return 0
        case .subtle: return 0.35
        case .balanced: return 0.55
        case .expressive: return 0.8
        }
    }
}

public enum ThemeSurfaceStyle: String, Codable, CaseIterable, Sendable {
    case solid, soft, glass, frosted, elevated, outlined, minimal

    public var defaultOpacity: Double {
        switch self {
        case .solid: return 0.96
        case .soft: return 0.78
        case .glass: return 0.48
        case .frosted: return 0.64
        case .elevated: return 0.82
        case .outlined: return 0.3
        case .minimal: return 0.18
        }
    }
}

public enum ThemeDensity: String, Codable, CaseIterable, Sendable {
    case compact, comfortable, spacious

    public var spacing: Double {
        switch self {
        case .compact: return 0.82
        case .comfortable: return 1
        case .spacious: return 1.18
        }
    }
}

public enum ThemeTypeFace: String, Codable, CaseIterable, Sendable {
    case system, rounded, serif, monospaced
}

public enum ThemeFontWeight: String, Codable, CaseIterable, Sendable {
    case light, regular, medium, semibold
}

public enum ThemeMotionPreset: String, Codable, CaseIterable, Sendable {
    case still, subtle, normal, fluid

    public var intensity: Double {
        switch self {
        case .still: return 0
        case .subtle: return 0.55
        case .normal: return 1
        case .fluid: return 1.3
        }
    }
}

/// The colours a theme's components share after the background palette. Every field is optional
/// in a theme file; an older file that only has the five original colours gets these defaults.
public struct ThemeColors: Codable, Equatable, Hashable, Sendable {
    public var secondaryAccent: String
    public var surface: String
    public var card: String
    public var border: String
    public var text: String
    public var muted: String
    public var glow: String
    public var selection: String
    public var accentMode: ThemeAccentMode

    public init(secondaryAccent: String = "#8AB4FF", surface: String = "#12151B", card: String = "#191D24",
                border: String = "#FFFFFF", text: String = "#F3F5F8", muted: String = "#A4AAB4",
                glow: String = "#8FB4FF", selection: String = "#FFFFFF", accentMode: ThemeAccentMode = .theme) {
        self.secondaryAccent = secondaryAccent
        self.surface = surface
        self.card = card
        self.border = border
        self.text = text
        self.muted = muted
        self.glow = glow
        self.selection = selection
        self.accentMode = accentMode
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let fallback = ThemeColors()
        secondaryAccent = try c.decodeIfPresent(String.self, forKey: .secondaryAccent) ?? fallback.secondaryAccent
        surface = try c.decodeIfPresent(String.self, forKey: .surface) ?? fallback.surface
        card = try c.decodeIfPresent(String.self, forKey: .card) ?? fallback.card
        border = try c.decodeIfPresent(String.self, forKey: .border) ?? fallback.border
        text = try c.decodeIfPresent(String.self, forKey: .text) ?? fallback.text
        muted = try c.decodeIfPresent(String.self, forKey: .muted) ?? fallback.muted
        glow = try c.decodeIfPresent(String.self, forKey: .glow) ?? fallback.glow
        selection = try c.decodeIfPresent(String.self, forKey: .selection) ?? fallback.selection
        accentMode = try c.decodeIfPresent(ThemeAccentMode.self, forKey: .accentMode) ?? .theme
    }
}

/// The background is independent of the component palette. The shader family still follows the
/// theme (Cosmic, Aurora, Sunset, Glass and the newer families); these knobs grade it.
public struct ThemeBackgroundSettings: Codable, Equatable, Hashable, Sendable {
    public var kind: ThemeBackgroundKind
    /// Empty means the theme's own deep/middle palette; a hex pair overrides just the background.
    public var topColor: String
    public var bottomColor: String
    public var brightness: Double
    public var saturation: Double
    public var blur: Double
    public var opacity: Double
    public var animationSpeed: Double
    public var intensity: Double
    public var vignette: Double
    public var gradientAngle: Double
    public var particleDensity: Double
    public var contrastOverlay: Double

    public init(kind: ThemeBackgroundKind = .theme, topColor: String = "", bottomColor: String = "", brightness: Double = 1, saturation: Double = 1,
                blur: Double = 0, opacity: Double = 1, animationSpeed: Double = 1, intensity: Double = 1,
                vignette: Double = 0.45, gradientAngle: Double = 180, particleDensity: Double = 0.5,
                contrastOverlay: Double = 0.12) {
        self.kind = kind
        self.topColor = topColor
        self.bottomColor = bottomColor
        self.brightness = brightness
        self.saturation = saturation
        self.blur = blur
        self.opacity = opacity
        self.animationSpeed = animationSpeed
        self.intensity = intensity
        self.vignette = vignette
        self.gradientAngle = gradientAngle
        self.particleDensity = particleDensity
        self.contrastOverlay = contrastOverlay
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let fallback = ThemeBackgroundSettings()
        kind = try c.decodeIfPresent(ThemeBackgroundKind.self, forKey: .kind) ?? fallback.kind
        topColor = try c.decodeIfPresent(String.self, forKey: .topColor) ?? fallback.topColor
        bottomColor = try c.decodeIfPresent(String.self, forKey: .bottomColor) ?? fallback.bottomColor
        brightness = try c.decodeIfPresent(Double.self, forKey: .brightness) ?? fallback.brightness
        saturation = try c.decodeIfPresent(Double.self, forKey: .saturation) ?? fallback.saturation
        blur = try c.decodeIfPresent(Double.self, forKey: .blur) ?? fallback.blur
        opacity = try c.decodeIfPresent(Double.self, forKey: .opacity) ?? fallback.opacity
        animationSpeed = try c.decodeIfPresent(Double.self, forKey: .animationSpeed) ?? fallback.animationSpeed
        intensity = try c.decodeIfPresent(Double.self, forKey: .intensity) ?? fallback.intensity
        vignette = try c.decodeIfPresent(Double.self, forKey: .vignette) ?? fallback.vignette
        gradientAngle = try c.decodeIfPresent(Double.self, forKey: .gradientAngle) ?? fallback.gradientAngle
        particleDensity = try c.decodeIfPresent(Double.self, forKey: .particleDensity) ?? fallback.particleDensity
        contrastOverlay = try c.decodeIfPresent(Double.self, forKey: .contrastOverlay) ?? fallback.contrastOverlay
    }
}

public struct ThemeEffectSettings: Codable, Equatable, Hashable, Sendable {
    public var preset: ThemeEffectPreset
    public var glow: Double
    public var blur: Double
    public var transparency: Double
    public var shadow: Double
    public var border: Double
    public var depth: Double

    public init(preset: ThemeEffectPreset = .balanced, glow: Double = 0.45, blur: Double = 0.55,
                transparency: Double = 0.62, shadow: Double = 0.55, border: Double = 0.5, depth: Double = 0.5) {
        self.preset = preset
        self.glow = glow
        self.blur = blur
        self.transparency = transparency
        self.shadow = shadow
        self.border = border
        self.depth = depth
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let fallback = ThemeEffectSettings()
        preset = try c.decodeIfPresent(ThemeEffectPreset.self, forKey: .preset) ?? fallback.preset
        glow = try c.decodeIfPresent(Double.self, forKey: .glow) ?? fallback.glow
        blur = try c.decodeIfPresent(Double.self, forKey: .blur) ?? fallback.blur
        transparency = try c.decodeIfPresent(Double.self, forKey: .transparency) ?? fallback.transparency
        shadow = try c.decodeIfPresent(Double.self, forKey: .shadow) ?? fallback.shadow
        border = try c.decodeIfPresent(Double.self, forKey: .border) ?? fallback.border
        depth = try c.decodeIfPresent(Double.self, forKey: .depth) ?? fallback.depth
    }
}

public struct ThemeSurfaceSettings: Codable, Equatable, Hashable, Sendable {
    public var style: ThemeSurfaceStyle
    public var cornerRadius: Double
    public var panelOpacity: Double
    public var cardOpacity: Double
    public var borderWidth: Double
    public var borderOpacity: Double
    public var shadow: Double

    public init(style: ThemeSurfaceStyle = .soft, cornerRadius: Double = 16, panelOpacity: Double = 0.78,
                cardOpacity: Double = 0.58, borderWidth: Double = 1, borderOpacity: Double = 0.16, shadow: Double = 0.55) {
        self.style = style
        self.cornerRadius = cornerRadius
        self.panelOpacity = panelOpacity
        self.cardOpacity = cardOpacity
        self.borderWidth = borderWidth
        self.borderOpacity = borderOpacity
        self.shadow = shadow
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let fallback = ThemeSurfaceSettings()
        style = try c.decodeIfPresent(ThemeSurfaceStyle.self, forKey: .style) ?? fallback.style
        cornerRadius = try c.decodeIfPresent(Double.self, forKey: .cornerRadius) ?? fallback.cornerRadius
        panelOpacity = try c.decodeIfPresent(Double.self, forKey: .panelOpacity) ?? fallback.panelOpacity
        cardOpacity = try c.decodeIfPresent(Double.self, forKey: .cardOpacity) ?? fallback.cardOpacity
        borderWidth = try c.decodeIfPresent(Double.self, forKey: .borderWidth) ?? fallback.borderWidth
        borderOpacity = try c.decodeIfPresent(Double.self, forKey: .borderOpacity) ?? fallback.borderOpacity
        shadow = try c.decodeIfPresent(Double.self, forKey: .shadow) ?? fallback.shadow
    }
}

public struct ThemeLayoutSettings: Codable, Equatable, Hashable, Sendable {
    public var density: ThemeDensity
    public var tileScale: Double
    public var spacing: Double
    public var heroScale: Double
    public var metadata: Bool
    public var titles: Bool
    public var heroInfo: Bool

    public init(density: ThemeDensity = .comfortable, tileScale: Double = 1, spacing: Double = 1,
                heroScale: Double = 1, metadata: Bool = true, titles: Bool = true, heroInfo: Bool = true) {
        self.density = density
        self.tileScale = tileScale
        self.spacing = spacing
        self.heroScale = heroScale
        self.metadata = metadata
        self.titles = titles
        self.heroInfo = heroInfo
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let fallback = ThemeLayoutSettings()
        density = try c.decodeIfPresent(ThemeDensity.self, forKey: .density) ?? fallback.density
        tileScale = try c.decodeIfPresent(Double.self, forKey: .tileScale) ?? fallback.tileScale
        spacing = try c.decodeIfPresent(Double.self, forKey: .spacing) ?? fallback.spacing
        heroScale = try c.decodeIfPresent(Double.self, forKey: .heroScale) ?? fallback.heroScale
        metadata = try c.decodeIfPresent(Bool.self, forKey: .metadata) ?? fallback.metadata
        titles = try c.decodeIfPresent(Bool.self, forKey: .titles) ?? fallback.titles
        heroInfo = try c.decodeIfPresent(Bool.self, forKey: .heroInfo) ?? fallback.heroInfo
    }
}

public struct ThemeTypographySettings: Codable, Equatable, Hashable, Sendable {
    public var scale: Double
    public var titleScale: Double
    public var metadataScale: Double
    public var face: ThemeTypeFace
    public var weight: ThemeFontWeight
    public var contrast: Double

    public init(scale: Double = 1, titleScale: Double = 1, metadataScale: Double = 1,
                face: ThemeTypeFace = .system, weight: ThemeFontWeight = .regular, contrast: Double = 1) {
        self.scale = scale
        self.titleScale = titleScale
        self.metadataScale = metadataScale
        self.face = face
        self.weight = weight
        self.contrast = contrast
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let fallback = ThemeTypographySettings()
        scale = try c.decodeIfPresent(Double.self, forKey: .scale) ?? fallback.scale
        titleScale = try c.decodeIfPresent(Double.self, forKey: .titleScale) ?? fallback.titleScale
        metadataScale = try c.decodeIfPresent(Double.self, forKey: .metadataScale) ?? fallback.metadataScale
        face = try c.decodeIfPresent(ThemeTypeFace.self, forKey: .face) ?? fallback.face
        weight = try c.decodeIfPresent(ThemeFontWeight.self, forKey: .weight) ?? fallback.weight
        contrast = try c.decodeIfPresent(Double.self, forKey: .contrast) ?? fallback.contrast
    }
}

public struct ThemeMotionSettings: Codable, Equatable, Hashable, Sendable {
    public var preset: ThemeMotionPreset
    public var enabled: Bool
    public var intensity: Double
    public var speed: Double
    public var hover: Double
    public var background: Double

    public init(preset: ThemeMotionPreset = .normal, enabled: Bool = true, intensity: Double = 1,
                speed: Double = 1, hover: Double = 1, background: Double = 1) {
        self.preset = preset
        self.enabled = enabled
        self.intensity = intensity
        self.speed = speed
        self.hover = hover
        self.background = background
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let fallback = ThemeMotionSettings()
        preset = try c.decodeIfPresent(ThemeMotionPreset.self, forKey: .preset) ?? fallback.preset
        enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled) ?? fallback.enabled
        intensity = try c.decodeIfPresent(Double.self, forKey: .intensity) ?? fallback.intensity
        speed = try c.decodeIfPresent(Double.self, forKey: .speed) ?? fallback.speed
        hover = try c.decodeIfPresent(Double.self, forKey: .hover) ?? fallback.hover
        background = try c.decodeIfPresent(Double.self, forKey: .background) ?? fallback.background
    }
}

/// The complete visual recipe over a theme's background. It is declarative data only: no paths,
/// commands, scripts or executable content. Missing fields in an older file become defaults.
public struct ThemeAppearance: Codable, Equatable, Hashable, Sendable {
    public var version: Int
    public var colors: ThemeColors
    public var background: ThemeBackgroundSettings
    public var effects: ThemeEffectSettings
    public var surfaces: ThemeSurfaceSettings
    public var layout: ThemeLayoutSettings
    public var typography: ThemeTypographySettings
    public var motion: ThemeMotionSettings

    public init(version: Int = 1, colors: ThemeColors = ThemeColors(), background: ThemeBackgroundSettings = ThemeBackgroundSettings(),
                effects: ThemeEffectSettings = ThemeEffectSettings(), surfaces: ThemeSurfaceSettings = ThemeSurfaceSettings(),
                layout: ThemeLayoutSettings = ThemeLayoutSettings(), typography: ThemeTypographySettings = ThemeTypographySettings(),
                motion: ThemeMotionSettings = ThemeMotionSettings()) {
        self.version = version
        self.colors = colors
        self.background = background
        self.effects = effects
        self.surfaces = surfaces
        self.layout = layout
        self.typography = typography
        self.motion = motion
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        version = try c.decodeIfPresent(Int.self, forKey: .version) ?? 1
        colors = try c.decodeIfPresent(ThemeColors.self, forKey: .colors) ?? ThemeColors()
        background = try c.decodeIfPresent(ThemeBackgroundSettings.self, forKey: .background) ?? ThemeBackgroundSettings()
        effects = try c.decodeIfPresent(ThemeEffectSettings.self, forKey: .effects) ?? ThemeEffectSettings()
        surfaces = try c.decodeIfPresent(ThemeSurfaceSettings.self, forKey: .surfaces) ?? ThemeSurfaceSettings()
        layout = try c.decodeIfPresent(ThemeLayoutSettings.self, forKey: .layout) ?? ThemeLayoutSettings()
        typography = try c.decodeIfPresent(ThemeTypographySettings.self, forKey: .typography) ?? ThemeTypographySettings()
        motion = try c.decodeIfPresent(ThemeMotionSettings.self, forKey: .motion) ?? ThemeMotionSettings()
    }

    /// The defaults for a built-in look, derived from its background palette so a copy starts
    /// coherent instead of blue over every theme.
    public static func defaults(for style: LookStyle) -> ThemeAppearance {
        let (deep, middle, bright) = style.palette
        let accent = bright
        let light = style.isLight
        var appearance = ThemeAppearance()
        appearance.colors = ThemeColors(
            secondaryAccent: ThemeDesign.hex(style.secondaryPalette.1),
            surface: ThemeDesign.hex(light ? SIMD3(0.90, 0.89, 0.86) : deep),
            card: ThemeDesign.hex(light ? SIMD3(0.95, 0.94, 0.91) : middle),
            border: light ? "#1B1D22" : "#FFFFFF",
            text: light ? "#181A1F" : "#F4F6F9",
            muted: light ? "#555A63" : "#AAB0BA",
            glow: ThemeDesign.hex(bright),
            selection: ThemeDesign.hex(accent),
            accentMode: .theme)
        appearance.background = ThemeBackgroundSettings(vignette: style.isGlass ? 0.30 : 0.45,
                                                        contrastOverlay: light ? 0.08 : 0.12)
        appearance.effects = ThemeEffectSettings(glow: style.isGlass ? 0.36 : 0.45,
                                                blur: style.isGlass ? 0.7 : 0.45,
                                                transparency: style.isGlass ? 0.72 : 0.55)
        appearance.surfaces = ThemeSurfaceSettings(style: style.isGlass ? .glass : .soft,
                                                   panelOpacity: style.isGlass ? 0.62 : 0.78,
                                                   cardOpacity: style.isGlass ? 0.46 : 0.58)
        appearance.motion = ThemeMotionSettings(preset: .normal)
        // Arctic is the frosted-pine look: a desaturated midnight forest with snow light, and
        // glass surfaces dark enough to keep the backdrop visible through thin cool hairlines.
        if style == .arctic {
            appearance.colors = ThemeColors(
                secondaryAccent: "#7FA6C9",
                surface: "#0A1318", card: "#0E171D",
                border: "#D8EAF0", text: "#F2F7F9", muted: "#C4D6DC",
                glow: "#8FD3E8", selection: "#8FD3E8", accentMode: .theme)
            appearance.background = ThemeBackgroundSettings(
                kind: .theme, brightness: 0.82, saturation: 0.72, blur: 0,
                opacity: 1, animationSpeed: 0.35, intensity: 0.72,
                vignette: 0.62, gradientAngle: 180, particleDensity: 0.2,
                contrastOverlay: 0.16)
            appearance.effects = ThemeEffectSettings(
                preset: .subtle, glow: 0.22, blur: 0.66, transparency: 0.5,
                shadow: 0.62, border: 0.42, depth: 0.55)
            appearance.surfaces = ThemeSurfaceSettings(
                style: .frosted, cornerRadius: 20, panelOpacity: 0.82,
                cardOpacity: 0.82, borderWidth: 1, borderOpacity: 0.16, shadow: 0.6)
            appearance.layout = ThemeLayoutSettings(
                density: .comfortable, tileScale: 1, spacing: 1, heroScale: 1,
                metadata: true, titles: true, heroInfo: true)
            appearance.typography = ThemeTypographySettings(
                scale: 1, titleScale: 1, metadataScale: 0.96,
                face: .system, weight: .regular, contrast: 1.05)
            appearance.motion = ThemeMotionSettings(
                preset: .subtle, enabled: true, intensity: 0.55, speed: 0.8,
                hover: 1, background: 0.6)
        }
        return appearance
    }

    /// Fills invalid colours and clamps every numeric knob into a range the interface can draw.
    public func normalized(for design: ThemeDesign) -> ThemeAppearance {
        var result = self
        let style = LookStyle.style(design.style)
        let fallback = ThemeAppearance.defaults(for: style)
        func colour(_ value: String, _ fallback: String) -> String {
            let candidate = ThemeDesign.validHex(value) ? value : fallback
            return ThemeDesign.hex(ThemeDesign.rgb(candidate) ?? SIMD3(0.1, 0.1, 0.1))
        }
        result.colors.secondaryAccent = colour(colors.secondaryAccent, fallback.colors.secondaryAccent)
        result.colors.surface = colour(colors.surface, fallback.colors.surface)
        result.colors.card = colour(colors.card, fallback.colors.card)
        result.colors.border = colour(colors.border, fallback.colors.border)
        result.colors.text = colour(colors.text, fallback.colors.text)
        result.colors.muted = colour(colors.muted, fallback.colors.muted)
        result.colors.glow = colour(colors.glow, fallback.colors.glow)
        result.colors.selection = colour(colors.selection, fallback.colors.selection)
        result.version = min(3, max(1, version))
        result.background.brightness = clamp(background.brightness, 0.4, 1.6)
        result.background.topColor = ThemeDesign.validHex(background.topColor) ? background.topColor.uppercased() : ""
        result.background.bottomColor = ThemeDesign.validHex(background.bottomColor) ? background.bottomColor.uppercased() : ""
        result.background.saturation = clamp(background.saturation, 0, 1.8)
        result.background.blur = clamp(background.blur, 0, 30)
        result.background.opacity = clamp(background.opacity, 0.1, 1)
        result.background.animationSpeed = clamp(background.animationSpeed, 0, 3)
        result.background.intensity = clamp(background.intensity, 0, 1.6)
        result.background.vignette = clamp(background.vignette, 0, 0.85)
        result.background.gradientAngle = clamp(background.gradientAngle, 0, 360)
        result.background.particleDensity = clamp(background.particleDensity, 0, 1)
        result.background.contrastOverlay = clamp(background.contrastOverlay, 0, 0.5)
        result.effects.glow = clamp(effects.glow, 0, 1)
        result.effects.blur = clamp(effects.blur, 0, 1)
        result.effects.transparency = clamp(effects.transparency, 0, 1)
        result.effects.shadow = clamp(effects.shadow, 0, 1)
        result.effects.border = clamp(effects.border, 0, 1)
        result.effects.depth = clamp(effects.depth, 0, 1)
        result.surfaces.cornerRadius = clamp(surfaces.cornerRadius, 0, 32)
        result.surfaces.panelOpacity = clamp(surfaces.panelOpacity, 0.1, 1)
        result.surfaces.cardOpacity = clamp(surfaces.cardOpacity, 0.05, 1)
        result.surfaces.borderWidth = clamp(surfaces.borderWidth, 0, 3)
        result.surfaces.borderOpacity = clamp(surfaces.borderOpacity, 0, 0.8)
        result.surfaces.shadow = clamp(surfaces.shadow, 0, 1)
        result.layout.tileScale = clamp(layout.tileScale, 0.75, 1.35)
        result.layout.spacing = clamp(layout.spacing, 0.75, 1.4)
        result.layout.heroScale = clamp(layout.heroScale, 0.8, 1.25)
        result.typography.scale = clamp(typography.scale, 0.85, 1.3)
        result.typography.titleScale = clamp(typography.titleScale, 0.85, 1.25)
        result.typography.metadataScale = clamp(typography.metadataScale, 0.85, 1.3)
        result.typography.contrast = clamp(typography.contrast, 0.7, 1.3)
        result.motion.intensity = clamp(motion.intensity, 0, 1.5)
        result.motion.speed = clamp(motion.speed, 0.2, 2.5)
        result.motion.hover = clamp(motion.hover, 0, 1.5)
        result.motion.background = clamp(motion.background, 0, 2)
        return result
    }

    private func clamp(_ value: Double, _ low: Double, _ high: Double) -> Double {
        guard value.isFinite else { return low }
        return min(high, max(low, value))
    }
}

/// A look someone made for the launcher (and the phone): one of the animated backgrounds in
/// their own colors, an accent, a full component recipe and maybe a picture or video behind it
/// all and menu music. Shared as one `.elvoratheme` file, a zip of theme.json and the files it
/// names.
public struct ThemeDesign: Codable, Equatable, Hashable, Identifiable, Sendable {
    public static let fileExtension = "elvoratheme"
    public static let currentVersion = 2

    public var id: String
    public var name: String
    public var author: String
    public var version: Int
    /// The animated background family: a LookStyle raw value (Cosmic 0 through Arctic 15).
    public var style: Int
    /// Deep, middle and bright tones of the background, and the accent, as #RRGGBB.
    public var deep: String
    public var middle: String
    public var bright: String
    public var accent: String
    /// The optional component recipe added in version 2. Old files have none and get the
    /// matching built-in defaults in `resolvedAppearance`.
    public var appearance: ThemeAppearance?
    /// File names inside the theme's folder.
    public var background: String?
    public var music: String?

    public init(id: String = UUID().uuidString.lowercased(), name: String, author: String, version: Int = ThemeDesign.currentVersion, style: Int, deep: String, middle: String, bright: String, accent: String,
                appearance: ThemeAppearance? = nil, background: String? = nil, music: String? = nil) {
        self.id = id
        self.name = name
        self.author = author
        self.version = version
        self.style = style
        self.deep = deep
        self.middle = middle
        self.bright = bright
        self.accent = accent
        self.appearance = appearance
        self.background = background
        self.music = music
    }

    public var palette: (SIMD3<Float>, SIMD3<Float>, SIMD3<Float>) {
        (Self.rgb(deep) ?? SIMD3(0.012, 0.024, 0.09), Self.rgb(middle) ?? SIMD3(0.04, 0.15, 0.42), Self.rgb(bright) ?? SIMD3(0.42, 0.64, 1))
    }

    public var accentRGB: SIMD3<Float> { Self.rgb(accent) ?? SIMD3(0.31, 0.58, 1) }
    public var secondaryAccentRGB: SIMD3<Float> { Self.rgb(resolvedAppearance.colors.secondaryAccent) ?? accentRGB }
    public var resolvedAppearance: ThemeAppearance {
        (appearance ?? .defaults(for: LookStyle.style(style))).normalized(for: self)
    }

    /// The theme's component colors for the current recipe.
    public var surfaceColor: SIMD3<Float> { Self.rgb(resolvedAppearance.colors.surface) ?? palette.1 }
    public var cardColor: SIMD3<Float> { Self.rgb(resolvedAppearance.colors.card) ?? palette.1 }
    public var textColor: SIMD3<Float> { Self.rgb(resolvedAppearance.colors.text) ?? SIMD3(0.95, 0.96, 0.98) }

    /// Whether the background file is a video, by its name.
    public var backgroundIsVideo: Bool {
        guard let background else { return false }
        return ["mp4", "mov", "m4v"].contains((background as NSString).pathExtension.lowercased())
    }

    public static func rgb(_ hex: String) -> SIMD3<Float>? {
        let digits = hex.hasPrefix("#") ? String(hex.dropFirst()) : hex
        guard digits.count == 6, let value = UInt32(digits, radix: 16) else { return nil }
        return SIMD3(Float((value >> 16) & 0xFF) / 255, Float((value >> 8) & 0xFF) / 255, Float(value & 0xFF) / 255)
    }

    public static func validHex(_ hex: String) -> Bool { rgb(hex) != nil }

    public static func hex(_ color: SIMD3<Float>) -> String {
        func byte(_ value: Float) -> Int { Int((min(1, max(0, value)) * 255).rounded()) }
        return String(format: "#%02X%02X%02X", byte(color.x), byte(color.y), byte(color.z))
    }

    /// A color from hue (0-360), saturation and brightness (0-1).
    public static func hsb(_ hue: Double, _ saturation: Double, _ brightness: Double) -> SIMD3<Float> {
        let h = (hue.truncatingRemainder(dividingBy: 360) + 360).truncatingRemainder(dividingBy: 360) / 60
        let c = brightness * saturation
        let x = c * (1 - abs(h.truncatingRemainder(dividingBy: 2) - 1))
        let m = brightness - c
        let (r, g, b): (Double, Double, Double)
        switch Int(h) {
        case 0: (r, g, b) = (c, x, 0)
        case 1: (r, g, b) = (x, c, 0)
        case 2: (r, g, b) = (0, c, x)
        case 3: (r, g, b) = (0, x, c)
        case 4: (r, g, b) = (x, 0, c)
        default: (r, g, b) = (c, 0, x)
        }
        return SIMD3(Float(r + m), Float(g + m), Float(b + m))
    }

    /// WCAG relative luminance and contrast, for theme validation and accessible previews.
    public static func luminance(_ color: SIMD3<Float>) -> Double {
        func linear(_ c: Float) -> Double { let value = Double(c); return value <= 0.04045 ? value / 12.92 : pow((value + 0.055) / 1.055, 2.4) }
        return 0.2126 * linear(color.x) + 0.7152 * linear(color.y) + 0.0722 * linear(color.z)
    }

    public static func contrast(_ a: SIMD3<Float>, _ b: SIMD3<Float>) -> Double {
        let (la, lb) = (luminance(a), luminance(b))
        return (max(la, lb) + 0.05) / (min(la, lb) + 0.05)
    }

    public func contrast(_ foreground: SIMD3<Float>, over background: SIMD3<Float>) -> Double {
        Self.contrast(foreground, background)
    }

    /// Trims metadata, repairs invalid colours and clamps appearance values. `/usr/bin/ditto`,
    /// paths and commands are never part of a theme: imported themes remain declarative data.
    public func normalized() -> ThemeDesign {
        var result = self
        result.name = String(name.trimmingCharacters(in: .whitespacesAndNewlines).prefix(80))
        if result.name.isEmpty { result.name = "Untitled theme" }
        result.author = String(author.trimmingCharacters(in: .whitespacesAndNewlines).prefix(80))
        result.version = max(1, min(99, version))
        let style = LookStyle.style(style)
        result.style = style.rawValue
        let fallback = ThemeAppearance.defaults(for: style)
        let builtIn = style.palette
        result.deep = Self.validHex(deep) ? deep : Self.hex(builtIn.0)
        result.middle = Self.validHex(middle) ? middle : Self.hex(builtIn.1)
        result.bright = Self.validHex(bright) ? bright : Self.hex(builtIn.2)
        result.accent = Self.validHex(accent) ? accent : (Self.validHex(fallback.colors.selection) ? fallback.colors.selection : Self.hex(builtIn.2))
        result.appearance = resolvedAppearance.normalized(for: result)
        result.appearance?.version = Self.currentVersion
        return result
    }

    /// A coherent recipe for a new custom theme based on a built-in look.
    public func withAppearance() -> ThemeDesign {
        var result = self
        if result.appearance == nil { result.appearance = .defaults(for: LookStyle.style(result.style)) }
        return result.normalized()
    }
}

extension LookStyle {
    /// A quiet second tone for dual-accent recipes.
    public var secondaryPalette: (SIMD3<Float>, SIMD3<Float>, SIMD3<Float>) {
        switch self {
        case .cosmic: return (SIMD3(0.42, 0.47, 0.58), SIMD3(0.64, 0.68, 0.76), SIMD3(0.82, 0.86, 0.94))
        case .aurora: return (SIMD3(0.05, 0.22, 0.28), SIMD3(0.24, 0.62, 0.58), SIMD3(0.58, 0.92, 0.88))
        case .sunset: return (SIMD3(0.28, 0.06, 0.08), SIMD3(0.62, 0.22, 0.18), SIMD3(1.0, 0.62, 0.38))
        case .glass: return (SIMD3(0.18, 0.34, 0.46), SIMD3(0.44, 0.66, 0.82), SIMD3(0.82, 0.94, 1.0))
        case .obsidian: return (SIMD3(0.22, 0.23, 0.26), SIMD3(0.46, 0.48, 0.52), SIMD3(0.76, 0.78, 0.82))
        case .neonTokyo: return (SIMD3(0.22, 0.02, 0.20), SIMD3(0.62, 0.04, 0.48), SIMD3(1.0, 0.26, 0.68))
        case .deepOcean: return (SIMD3(0.02, 0.14, 0.24), SIMD3(0.06, 0.38, 0.50), SIMD3(0.34, 0.86, 0.92))
        case .ember: return (SIMD3(0.20, 0.08, 0.03), SIMD3(0.52, 0.22, 0.06), SIMD3(1.0, 0.62, 0.24))
        case .phantom: return (SIMD3(0.12, 0.05, 0.22), SIMD3(0.32, 0.16, 0.50), SIMD3(0.78, 0.58, 1.0))
        case .tactical: return (SIMD3(0.10, 0.14, 0.10), SIMD3(0.28, 0.34, 0.24), SIMD3(0.76, 0.68, 0.46))
        case .nordic: return (SIMD3(0.16, 0.24, 0.30), SIMD3(0.40, 0.54, 0.62), SIMD3(0.82, 0.92, 0.98))
        case .whiteout: return (SIMD3(0.22, 0.26, 0.34), SIMD3(0.46, 0.52, 0.62), SIMD3(0.36, 0.56, 1.0))
        case .synthwave: return (SIMD3(0.24, 0.04, 0.26), SIMD3(0.62, 0.10, 0.48), SIMD3(1.0, 0.55, 0.35))
        case .carbon: return (SIMD3(0.20, 0.22, 0.24), SIMD3(0.42, 0.44, 0.46), SIMD3(0.72, 0.76, 0.80))
        case .crimson: return (SIMD3(0.22, 0.02, 0.04), SIMD3(0.54, 0.04, 0.08), SIMD3(1.0, 0.30, 0.34))
        case .arctic: return (SIMD3(0.039, 0.102, 0.125), SIMD3(0.184, 0.333, 0.388), SIMD3(0.624, 0.796, 0.855))
        }
    }
}
