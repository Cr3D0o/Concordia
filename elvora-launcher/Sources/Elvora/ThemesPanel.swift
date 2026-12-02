import ElvoraCore
import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// Themes: the ones on this Mac and the ones people share on the Hub, and the Theme Studio
/// that makes one, its changes drawn behind the panel as they are made.
extension AppModel {
    enum HubState: Equatable {
        case idle, loading, failed
        case loaded([ThemeHub.Theme])
    }

    func reloadDesigns() {
        designs = themes.all
    }

    func activate(_ design: ThemeDesign?) {
        withAnimation(Motion.fade) { preferences.customTheme = design?.id }
        Sounds.shared.play(.select)
    }

    /// Try a built-in or installed theme without changing the saved choice.
    func previewTheme(_ theme: Theme) {
        withAnimation(Motion.fade) { themePreview = .builtin(theme) }
        Sounds.shared.play(.move)
    }

    func previewTheme(_ design: ThemeDesign) {
        withAnimation(Motion.fade) { themePreview = .design(design) }
        Sounds.shared.play(.move)
    }

    /// Commit the gallery's trial and leave the gallery open, so the user sees the selection.
    func applyThemePreview() {
        guard let themePreview else { return }
        switch themePreview {
        case .builtin(let theme):
            withAnimation(Motion.fade) { preferences.theme = theme; preferences.customTheme = nil }
        case .design(let design):
            guard designs.contains(where: { $0.id == design.id }) else {
                // A Hub card can be tried before it is installed. The hero says Install, and the
                // keyboard's Select must do the same thing the hero does: install it, then let
                // the launcher activate it. Otherwise Enter on a Hub preview was a no-op.
                if case .loaded(let shared) = hub, let theme = shared.first(where: { $0.id == design.id }) {
                    self.themePreview = nil
                    Sounds.shared.play(.select)
                    installFromHub(theme)
                } else {
                    self.themePreview = nil
                    Sounds.shared.play(.back)
                }
                return
            }
            withAnimation(Motion.fade) { preferences.theme = Theme(rawValue: design.style) ?? preferences.theme; preferences.customTheme = design.id }
        }
        self.themePreview = nil
        Sounds.shared.play(.select)
    }

    func discardThemePreview() {
        withAnimation(Motion.fade) { themePreview = nil }
    }

    func cancelThemePreview() {
        discardThemePreview()
        Sounds.shared.play(.back)
    }

    /// The gallery's own keys: arrows try the next theme, Select applies the trial, Back ends it
    /// or leaves. It deliberately does not reuse the settings row list, which is a different
    /// screen (the Settings → Themes category).
    func themeGalleryCommand(_ command: Command) -> Bool {
        func order() -> [ThemePreview] {
            Array(Theme.allCases).map(ThemePreview.builtin) + designs.map(ThemePreview.design)
        }
        func currentIndex(_ all: [ThemePreview]) -> Int? {
            guard let themePreview else { return nil }
            return all.firstIndex(of: themePreview)
        }
        let all = order()
        switch command {
        case .left, .up:
            guard !all.isEmpty else { return true }
            let index = (currentIndex(all) ?? 0) - 1
            withAnimation(Motion.fade) { themePreview = all[(index + all.count) % all.count] }
            Sounds.shared.play(.move)
            return true
        case .right, .down:
            guard !all.isEmpty else { return true }
            let index = (currentIndex(all) ?? -1) + 1
            withAnimation(Motion.fade) { themePreview = all[index % all.count] }
            Sounds.shared.play(.move)
            return true
        case .select:
            guard themePreview != nil else { return false }
            applyThemePreview()
            return true
        case .back, .options:
            if themePreview != nil { cancelThemePreview() } else { backFromThemes() }
            return true
        default:
            return false
        }
    }

    /// Applies a coordinated recipe. A built-in is copied first, so the original stays intact.
    func applyPreset(_ preset: ThemePreset) {
        if var design = activeDesign {
            var appearance = design.resolvedAppearance
            preset.apply(to: &appearance)
            design.appearance = appearance
            edit { $0.appearance = appearance }
        } else if let saved = makeCustomTheme(from: preferences.theme) {
            var appearance = saved.resolvedAppearance
            preset.apply(to: &appearance)
            edit { $0.appearance = appearance }
        }
        Sounds.shared.play(.select)
    }

    /// Saves the current recipe under a name the user chooses, without touching the theme file
    /// until it is applied. The prompt is native because the Studio is a keyboard-first panel.
    func saveCurrentPreset() {
        guard let design = activeDesign else { return }
        let alert = NSAlert()
        alert.messageText = "Save this look"
        alert.informativeText = "It becomes a preset you can apply to any theme."
        alert.addButton(withTitle: "Save")
        alert.addButton(withTitle: "Cancel")
        let field = NSTextField(frame: NSRect(x: 0, y: 0, width: 260, height: 24))
        field.stringValue = "\(design.name) look \(savedPresets.count + 1)"
        alert.accessoryView = field
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        let name = field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return }
        savedPresets.append(SavedThemePreset(name: String(name.prefix(60)), appearance: design.resolvedAppearance))
        SavedThemePresetStore.save(savedPresets)
        show(T.text(.themeSaved), symbol: "bookmark.fill")
    }

    func applySavedPreset(_ preset: SavedThemePreset) {
        guard activeDesign != nil else { return }
        var appearance = preset.appearance
        appearance.version = ThemeDesign.currentVersion
        edit { $0.appearance = appearance }
        Sounds.shared.play(.select)
    }

    func renameSavedPreset(_ preset: SavedThemePreset) {
        let alert = NSAlert()
        alert.messageText = "Rename preset"
        alert.addButton(withTitle: "Rename")
        alert.addButton(withTitle: "Cancel")
        let field = NSTextField(frame: NSRect(x: 0, y: 0, width: 260, height: 24))
        field.stringValue = preset.name
        alert.accessoryView = field
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        let name = field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, let index = savedPresets.firstIndex(where: { $0.id == preset.id }) else { return }
        savedPresets[index].name = String(name.prefix(60))
        SavedThemePresetStore.save(savedPresets)
    }

    func deleteSavedPreset(_ preset: SavedThemePreset) {
        savedPresets.removeAll { $0.id == preset.id }
        SavedThemePresetStore.save(savedPresets)
        Sounds.shared.play(.back)
    }

    /// A named copy of a theme, saved immediately and selected for editing.
    @discardableResult
    func makeCustomTheme(from style: Theme, name: String? = nil) -> ThemeDesign? {
        let (deep, middle, bright) = style.palette
        let accent = style.defaultAccent.colorRGB
        let design = ThemeDesign(name: name ?? "\(style.title) Custom", author: preferences.profileName, style: style.rawValue,
                                 deep: ThemeDesign.hex(deep), middle: ThemeDesign.hex(middle), bright: ThemeDesign.hex(bright),
                                 accent: ThemeDesign.hex(accent), appearance: .defaults(for: style))
        guard let saved = try? themes.save(design, background: nil, music: nil) else {
            show(T.text(.themeSaveFailed), symbol: "exclamationmark.triangle.fill")
            return nil
        }
        reloadDesigns()
        preferences.customTheme = saved.id
        return saved
    }

    func duplicateDesign(_ design: ThemeDesign) {
        var copy = design
        copy.id = UUID().uuidString.lowercased()
        copy.name = "\(design.name) Copy"
        if let saved = try? themes.save(copy, background: nil, music: nil) {
            reloadDesigns()
            activate(saved)
            show(T.text(.themeSaved), symbol: "checkmark.circle.fill")
        }
    }

    func resetDesign(_ design: ThemeDesign) {
        var reset = design
        reset.appearance = .defaults(for: Theme(rawValue: design.style) ?? .cosmic)
        if let saved = try? themes.save(reset, background: nil, music: nil) {
            reloadDesigns()
            show(T.text(.themeSaved), symbol: "arrow.counterclockwise")
        }
    }

    /// The Studio goes back to the themes, the themes back to Settings on the row that opened them.
    func backFromThemes() {
        guard capturing == nil else { return }
        if overlay == .studio {
            open(.themes)
            return
        }
        Sounds.shared.play(.back)
        withAnimation(Motion.overlay) { overlay = .settings }
        let categories = panelCategories()
        for (index, category) in categories.enumerated() {
            if let row = category.rows.firstIndex(where: { $0.id == "themes" }) {
                panelCategory = index
                panelRow = row
                panelInRows = true
            }
        }
    }

    // MARK: Rows

    func themeRows() -> [PanelRow] {
        var rows = [PanelRow(id: "mac", title: T.text(.themesOnMac), kind: .info(""))]
        for theme in Theme.allCases {
            let active = activeDesign == nil && preferences.theme == theme
            rows.append(PanelRow(id: "builtin-\(theme.rawValue)", title: theme.title, detail: active ? T.text(.themeActive) : nil, symbol: active ? "checkmark.circle.fill" : "paintpalette",
                                 kind: .action(destructive: false) { [weak self] in
                                     self?.preferences.theme = theme
                                     self?.activate(nil)
                                 }))
        }
        for design in designs {
            let active = activeDesign?.id == design.id
            let by = design.author.isEmpty ? nil : T.format(.themeBy, design.author)
            rows.append(PanelRow(id: "design-\(design.id)", title: design.name, detail: active ? [by, T.text(.themeActive)].compactMap { $0 }.joined(separator: " · ") : by,
                                 symbol: active ? "checkmark.circle.fill" : "paintpalette.fill", kind: .action(destructive: false) { [weak self] in self?.activate(design) }))
        }
        rows.append(PanelRow(id: "studio", title: T.text(.themeStudio), detail: T.text(.themeStudioDetail), symbol: "wand.and.stars", kind: .action(destructive: false) { [weak self] in self?.openStudio() }))
        rows.append(PanelRow(id: "file", title: T.text(.installThemeFile), symbol: "square.and.arrow.down", kind: .action(destructive: false) { [weak self] in self?.chooseThemeFile() }))
        rows.append(PanelRow(id: "hub", title: T.text(.themesHub), kind: .info("")))
        switch hub {
        case .idle, .loading:
            rows.append(PanelRow(id: "hub-loading", title: T.text(.hubLoading), kind: .info("")))
        case .failed:
            rows.append(PanelRow(id: "hub-retry", title: T.text(.hubFailed), symbol: "arrow.clockwise", kind: .action(destructive: false) { [weak self] in self?.loadHub(again: true) }))
        case .loaded(let shared) where shared.isEmpty:
            rows.append(PanelRow(id: "hub-empty", title: T.text(.hubEmpty), kind: .info("")))
        case .loaded(let shared):
            for theme in shared {
                let installed = designs.first { $0.id == theme.id }
                let current = installed.map { $0.version >= theme.design.version } ?? false
                // △ wears a theme of Elvora's Hub on the user's profile (ProfileLook.swift).
                let worn = wornThemeID == theme.id && hubWearOption(theme) != nil
                rows.append(PanelRow(id: "hub-\(theme.id)", title: theme.name, detail: [T.format(.themeBy, theme.design.author), worn ? TL.text(.profileThemeWorn) : nil].compactMap { $0 }.joined(separator: " · "),
                                     symbol: current ? "checkmark.circle" : "arrow.down.circle",
                                     kind: .action(destructive: false) { [weak self] in
                                         guard let self else { return }
                                         if current, let installed { self.activate(installed) } else { self.installFromHub(theme) }
                                     }, option: hubWearOption(theme)))
            }
        }
        rows.append(PanelRow(id: "share", title: T.text(.shareTheme), detail: T.text(.shareThemeHint), symbol: "square.and.arrow.up", kind: .action(destructive: false) { [weak self] in
            guard let self else { return }
            if let design = self.activeDesign { self.share(design) } else { self.openStudio() }
        }))
        return rows
    }

    func studioRows() -> [PanelRow] {
        guard let design = activeDesign else { return [] }
        let knobs = ThemeKnobs(design)
        func degrees(_ value: Int) -> String { "\(value)°" }
        var rows = [
            PanelRow(id: "name", title: T.text(.themeName), symbol: "textformat", kind: .text(design.name) { [weak self] text in self?.edit { $0.name = text } }),
            PanelRow(id: "author", title: T.text(.themeAuthor), symbol: "person", kind: .text(design.author) { [weak self] text in self?.edit { $0.author = text } }),
            PanelRow(id: "motion", title: T.text(.themeMotion), symbol: "wind", kind: .choice(options: Theme.allCases.map(\.title), selected: min(Theme.allCases.count - 1, max(0, design.style))) { [weak self] index in
                self?.edit { $0.style = index }
            }),
            // Players: from 300° to 50° took fifty presses. A press now turns 20° (the wheel in
            // 18, and every 60° landmark still on it) and the wheel goes round; held, − and +
            // repeat, and at the keyboard the number can be typed.
            PanelRow(id: "hue", title: T.text(.themeHue), symbol: "paintpalette", kind: .stepper(value: Int(knobs.hue) % 360, range: 0...359, step: ThemeKnobs.hueStep, format: degrees) { [weak self] value in
                self?.turn { $0.hue = Double(value) }
            }, cycle: 360, typable: true),
            PanelRow(id: "highlight", title: T.text(.themeHighlight), symbol: "sparkles", kind: .stepper(value: Int(knobs.highlight), range: -90...90, step: 10, format: degrees) { [weak self] value in
                self?.turn { $0.highlight = Double(value) }
            }, typable: true),
            PanelRow(id: "depth", title: T.text(.themeDepth), symbol: "sun.max", kind: .stepper(value: knobs.depth, range: 1...10, step: 1, format: String.init) { [weak self] value in
                self?.turn { $0.depth = value }
            }, typable: true),
            PanelRow(id: "accent", title: T.text(.themeAccent), symbol: "circle.lefthalf.filled", kind: .stepper(value: Int(knobs.accentHue) % 360, range: 0...359, step: ThemeKnobs.hueStep, format: degrees) { [weak self] value in
                self?.turn { $0.accentHue = Double(value) }
            }, cycle: 360, typable: true),
            PanelRow(id: "background", title: T.text(.themeBackground), detail: design.background == nil ? T.text(.themeNoFile) : T.text(design.backgroundIsVideo ? .backgroundVideo : .backgroundImage),
                     symbol: "photo.on.rectangle", kind: .action(destructive: false) { [weak self] in self?.chooseThemeFile(music: false) }),
        ]
        if design.background != nil {
            rows.append(PanelRow(id: "background-off", title: T.text(.themeRemoveBackground), symbol: "xmark.circle", kind: .action(destructive: false) { [weak self] in self?.edit { $0.background = nil } }))
        }
        rows.append(PanelRow(id: "music", title: T.text(.themeMusic), detail: design.music == nil ? T.text(.themeNoFile) : T.text(.themeMusicDetail), symbol: "music.note",
                             kind: .action(destructive: false) { [weak self] in self?.chooseThemeFile(music: true) }))
        if design.music != nil {
            rows.append(PanelRow(id: "music-off", title: T.text(.themeRemoveMusic), symbol: "xmark.circle", kind: .action(destructive: false) { [weak self] in self?.edit { $0.music = nil } }))
        }
        rows += appearanceRows(design)
        rows += [
            PanelRow(id: "export", title: T.text(.exportTheme), detail: T.text(.exportThemeDetail), symbol: "square.and.arrow.down.on.square", kind: .action(destructive: false) { [weak self] in
                _ = self?.export(design)
            }),
            PanelRow(id: "share", title: T.text(.shareTheme), detail: togetherUser != nil ? TS.text(.hubShareDetail) : T.text(.shareThemeDetail), symbol: "square.and.arrow.up", kind: .action(destructive: false) { [weak self] in self?.share(design) }),
            PanelRow(id: "delete", title: T.text(.deleteTheme), symbol: "trash", kind: .action(destructive: true) { [weak self] in self?.deleteDesign(design) }),
        ]
        return rows
    }

    // MARK: Appearance recipe

    /// The Studio's organised recipe controls. Each row changes the live `ThemeAppearance`, so
    /// the home screen behind the panel updates before the next frame; a built-in was copied
    /// into a custom theme by `openStudio`, so the original is never overwritten.
    private func appearanceRows(_ design: ThemeDesign) -> [PanelRow] {
        let appearance = design.resolvedAppearance
        let colors = appearance.colors
        func percent(_ value: Int) -> String { "\(value)%" }
        func degrees(_ value: Int) -> String { "\(value)°" }
        var rows: [PanelRow] = []

        rows.append(Self.settingsSection("studio-appearance", T.text(.studioColors)))
        rows.append(PanelRow(id: "accentMode", title: T.text(.themeAccent), symbol: "circle.lefthalf.filled",
                             kind: .choice(options: ["Theme", "Single", "Dual", "Gradient"], selected: ThemeAccentMode.allCases.firstIndex(of: colors.accentMode) ?? 0) { [weak self] index in
                                 self?.editAppearance { $0.colors.accentMode = ThemeAccentMode.allCases[index] }
                             }))
        rows.append(colourRow("colorSecondary", T.text(.studioSecondaryAccent), colors.secondaryAccent, \.secondaryAccent, "circle.dotted"))
        rows.append(colourRow("colorSurface", T.text(.studioSurfaceColor), colors.surface, \.surface, "square.fill"))
        rows.append(colourRow("colorCard", T.text(.studioCardColor), colors.card, \.card, "rectangle.fill"))
        rows.append(colourRow("colorBorder", T.text(.studioBorderColor), colors.border, \.border, "square.dashed"))
        rows.append(colourRow("colorText", T.text(.studioTextColor), colors.text, \.text, "textformat"))
        rows.append(colourRow("colorMuted", T.text(.studioMutedColor), colors.muted, \.muted, "textformat.alt"))
        rows.append(colourRow("colorGlow", T.text(.studioGlowColor), colors.glow, \.glow, "sun.max.fill"))
        rows.append(colourRow("colorSelection", T.text(.studioSelectionColor), colors.selection, \.selection, "cursorarrow.rays"))

        rows.append(Self.settingsSection("studio-background-section", T.text(.studioBackground)))
        rows.append(PanelRow(id: "backgroundKind", title: T.text(.studioBackgroundType), symbol: "photo.on.rectangle",
                             kind: .choice(options: ThemeBackgroundKind.allCases.map(backgroundName), selected: ThemeBackgroundKind.allCases.firstIndex(of: appearance.background.kind) ?? 0) { [weak self] index in
                                 self?.editAppearance { $0.background.kind = ThemeBackgroundKind.allCases[index] }
                             }))
        rows.append(PanelRow(id: "backgroundTop", title: "Gradient top colour", detail: appearance.background.topColor.isEmpty ? "Theme" : appearance.background.topColor, symbol: "square.topthird.filled", kind: .text(appearance.background.topColor) { [weak self] text in
            let hex = text.trimmingCharacters(in: .whitespacesAndNewlines).uppercased()
            guard hex.isEmpty || ThemeDesign.validHex(hex) else { return }
            self?.editAppearance { $0.background.topColor = hex }
        }, typable: false))
        rows.append(PanelRow(id: "backgroundBottom", title: "Gradient bottom colour", detail: appearance.background.bottomColor.isEmpty ? "Theme" : appearance.background.bottomColor, symbol: "square.bottomthird.filled", kind: .text(appearance.background.bottomColor) { [weak self] text in
            let hex = text.trimmingCharacters(in: .whitespacesAndNewlines).uppercased()
            guard hex.isEmpty || ThemeDesign.validHex(hex) else { return }
            self?.editAppearance { $0.background.bottomColor = hex }
        }, typable: false))
        rows.append(stepperRow("backgroundBrightness", T.text(.studioBrightness), Int((appearance.background.brightness * 100).rounded()), 40...160, 5, percent, { $0.background.brightness = Double($1) / 100 }))
        rows.append(stepperRow("backgroundSaturation", T.text(.studioSaturation), Int((appearance.background.saturation * 100).rounded()), 0...180, 5, percent, { $0.background.saturation = Double($1) / 100 }))
        rows.append(stepperRow("backgroundBlur", T.text(.studioBlur), Int(appearance.background.blur.rounded()), 0...30, 1, { String($0) }, { $0.background.blur = Double($1) }))
        rows.append(stepperRow("backgroundVignette", T.text(.studioVignette), Int((appearance.background.vignette * 100).rounded()), 0...85, 5, percent, { $0.background.vignette = Double($1) / 100 }))
        rows.append(stepperRow("backgroundSpeed", T.text(.studioAnimationSpeed), Int((appearance.background.animationSpeed * 100).rounded()), 0...300, 10, percent, { $0.background.animationSpeed = Double($1) / 100 }))
        rows.append(stepperRow("backgroundIntensity", T.text(.studioIntensity), Int((appearance.background.intensity * 100).rounded()), 0...160, 5, percent, { $0.background.intensity = Double($1) / 100 }))
        rows.append(stepperRow("backgroundGradient", T.text(.studioGradientAngle), Int(appearance.background.gradientAngle.rounded()), 0...360, 15, degrees, { $0.background.gradientAngle = Double($1) }, cycle: 360))
        rows.append(stepperRow("backgroundParticles", T.text(.studioParticles), Int((appearance.background.particleDensity * 100).rounded()), 0...100, 5, percent, { $0.background.particleDensity = Double($1) / 100 }))

        rows.append(Self.settingsSection("studio-effects-section", T.text(.studioEffects)))
        rows.append(PanelRow(id: "effectPreset", title: T.text(.studioEffectPreset), symbol: "sparkles",
                             kind: .choice(options: ThemeEffectPreset.allCases.map { $0.rawValue.capitalized }, selected: ThemeEffectPreset.allCases.firstIndex(of: appearance.effects.preset) ?? 2) { [weak self] index in
                                 let preset = ThemeEffectPreset.allCases[index]
                                 self?.editAppearance { $0.effects.preset = preset; $0.effects.glow = preset.glow; $0.effects.blur = preset.blur }
                             }))
        rows.append(stepperRow("effectGlow", T.text(.studioGlow), Int((appearance.effects.glow * 100).rounded()), 0...100, 5, percent, { $0.effects.glow = Double($1) / 100 }))
        rows.append(stepperRow("effectBlur", T.text(.studioBlur), Int((appearance.effects.blur * 100).rounded()), 0...100, 5, percent, { $0.effects.blur = Double($1) / 100 }))
        rows.append(stepperRow("effectTransparency", TG.text(.transparency), Int((appearance.effects.transparency * 100).rounded()), 0...100, 5, percent, { $0.effects.transparency = Double($1) / 100 }))
        rows.append(stepperRow("effectShadow", T.text(.studioShadow), Int((appearance.effects.shadow * 100).rounded()), 0...100, 5, percent, { $0.effects.shadow = Double($1) / 100 }))
        rows.append(stepperRow("effectBorder", T.text(.studioBorderStrength), Int((appearance.effects.border * 100).rounded()), 0...100, 5, percent, { $0.effects.border = Double($1) / 100 }))
        rows.append(stepperRow("effectDepth", T.text(.studioSurfaceStyle), Int((appearance.effects.depth * 100).rounded()), 0...100, 5, percent, { $0.effects.depth = Double($1) / 100 }))

        rows.append(Self.settingsSection("studio-surfaces-section", T.text(.studioSurfaces)))
        rows.append(PanelRow(id: "surfaceStyle", title: T.text(.studioSurfaceStyle), symbol: "square.on.square",
                             kind: .choice(options: ThemeSurfaceStyle.allCases.map { $0.rawValue.capitalized }, selected: ThemeSurfaceStyle.allCases.firstIndex(of: appearance.surfaces.style) ?? 1) { [weak self] index in
                                 self?.editAppearance { $0.surfaces.style = ThemeSurfaceStyle.allCases[index] }
                             }))
        rows.append(stepperRow("surfaceRadius", T.text(.studioCornerRadius), Int(appearance.surfaces.cornerRadius.rounded()), 0...32, 1, { String($0) }, { $0.surfaces.cornerRadius = Double($1) }))
        rows.append(stepperRow("surfacePanel", T.text(.studioPanelOpacity), Int((appearance.surfaces.panelOpacity * 100).rounded()), 10...100, 5, percent, { $0.surfaces.panelOpacity = Double($1) / 100 }))
        rows.append(stepperRow("surfaceCard", T.text(.studioCardOpacity), Int((appearance.surfaces.cardOpacity * 100).rounded()), 5...100, 5, percent, { $0.surfaces.cardOpacity = Double($1) / 100 }))
        rows.append(stepperRow("surfaceBorder", T.text(.studioBorderWidth), Int(appearance.surfaces.borderWidth.rounded()), 0...3, 1, { String($0) }, { $0.surfaces.borderWidth = Double($1) }))
        rows.append(stepperRow("surfaceBorderOpacity", T.text(.studioBorderOpacity), Int((appearance.surfaces.borderOpacity * 100).rounded()), 0...80, 5, percent, { $0.surfaces.borderOpacity = Double($1) / 100 }))
        rows.append(stepperRow("surfaceShadow", T.text(.studioShadow), Int((appearance.surfaces.shadow * 100).rounded()), 0...100, 5, percent, { $0.surfaces.shadow = Double($1) / 100 }))

        rows.append(Self.settingsSection("studio-layout-section", T.text(.studioLayout)))
        rows.append(PanelRow(id: "layoutDensity", title: T.text(.studioDensity), symbol: "rectangle.grid.2x2",
                             kind: .choice(options: ThemeDensity.allCases.map { $0.rawValue.capitalized }, selected: ThemeDensity.allCases.firstIndex(of: appearance.layout.density) ?? 1) { [weak self] index in
                                 self?.editAppearance { $0.layout.density = ThemeDensity.allCases[index] }
                             }))
        rows.append(stepperRow("layoutTiles", T.text(.studioTileSize), Int((appearance.layout.tileScale * 100).rounded()), 75...135, 5, percent, { $0.layout.tileScale = Double($1) / 100 }))
        rows.append(stepperRow("layoutSpacing", T.text(.studioSpacing), Int((appearance.layout.spacing * 100).rounded()), 75...140, 5, percent, { $0.layout.spacing = Double($1) / 100 }))
        rows.append(stepperRow("layoutHero", T.text(.studioHeroSize), Int((appearance.layout.heroScale * 100).rounded()), 80...125, 5, percent, { $0.layout.heroScale = Double($1) / 100 }))
        rows.append(PanelRow(id: "layoutMetadata", title: T.text(.studioShowMetadata), symbol: "info.circle", kind: .toggle(appearance.layout.metadata) { [weak self] value in self?.editAppearance { $0.layout.metadata = value } }))
        rows.append(PanelRow(id: "layoutTitles", title: T.text(.studioShowTitles), symbol: "character", kind: .toggle(appearance.layout.titles) { [weak self] value in self?.editAppearance { $0.layout.titles = value } }))

        rows.append(Self.settingsSection("studio-motion-section", T.text(.studioMotion)))
        rows.append(PanelRow(id: "motionPreset", title: T.text(.studioMotionPreset), symbol: "wind",
                             kind: .choice(options: ThemeMotionPreset.allCases.map { $0.rawValue.capitalized }, selected: ThemeMotionPreset.allCases.firstIndex(of: appearance.motion.preset) ?? 2) { [weak self] index in
                                 let preset = ThemeMotionPreset.allCases[index]
                                 self?.editAppearance { $0.motion.preset = preset; $0.motion.enabled = preset != .still; $0.motion.intensity = preset.intensity }
                             }))
        rows.append(PanelRow(id: "motionEnabled", title: T.text(.motion), symbol: "playpause", kind: .toggle(appearance.motion.enabled) { [weak self] value in self?.editAppearance { $0.motion.enabled = value } }))
        rows.append(stepperRow("motionIntensity", T.text(.studioMotionIntensity), Int((appearance.motion.intensity * 100).rounded()), 0...150, 5, percent, { $0.motion.intensity = Double($1) / 100 }))
        rows.append(stepperRow("motionSpeed", T.text(.studioTransitions), Int((appearance.motion.speed * 100).rounded()), 20...250, 5, percent, { $0.motion.speed = Double($1) / 100 }))

        rows.append(Self.settingsSection("studio-typography-section", T.text(.studioTypography)))
        rows.append(stepperRow("typeScale", T.text(.studioTextScale), Int((appearance.typography.scale * 100).rounded()), 85...130, 5, percent, { $0.typography.scale = Double($1) / 100 }))
        rows.append(stepperRow("typeTitle", T.text(.studioTitleScale), Int((appearance.typography.titleScale * 100).rounded()), 85...125, 5, percent, { $0.typography.titleScale = Double($1) / 100 }))
        rows.append(stepperRow("typeMeta", T.text(.studioMetadataScale), Int((appearance.typography.metadataScale * 100).rounded()), 85...130, 5, percent, { $0.typography.metadataScale = Double($1) / 100 }))
        rows.append(PanelRow(id: "typeFace", title: T.text(.studioFont), symbol: "textformat",
                             kind: .choice(options: ThemeTypeFace.allCases.map { $0.rawValue.capitalized }, selected: ThemeTypeFace.allCases.firstIndex(of: appearance.typography.face) ?? 0) { [weak self] index in
                                 self?.editAppearance { $0.typography.face = ThemeTypeFace.allCases[index] }
                             }))
        rows.append(PanelRow(id: "typeWeight", title: T.text(.studioFontWeight), symbol: "bold",
                             kind: .choice(options: ThemeFontWeight.allCases.map { $0.rawValue.capitalized }, selected: ThemeFontWeight.allCases.firstIndex(of: appearance.typography.weight) ?? 1) { [weak self] index in
                                 self?.editAppearance { $0.typography.weight = ThemeFontWeight.allCases[index] }
                             }))
        rows.append(stepperRow("typeContrast", T.text(.studioContrast), Int((appearance.typography.contrast * 100).rounded()), 70...130, 5, percent, { $0.typography.contrast = Double($1) / 100 }))

        rows.append(Self.settingsSection("studio-advanced-section", T.text(.studioAdvanced)))
        rows.append(PanelRow(id: "studioPreset", title: T.text(.studioPreset), symbol: "wand.and.stars",
                             kind: .choice(options: ThemePreset.allCases.map(\.title), selected: 0) { [weak self] index in
                                 self?.applyPreset(ThemePreset.allCases[index])
                             }))
        rows.append(PanelRow(id: "savePreset", title: "Save current look as a preset", symbol: "bookmark.badge.plus", kind: .action(destructive: false) { [weak self] in self?.saveCurrentPreset() }))
        for preset in savedPresets {
            rows.append(PanelRow(id: "preset-\(preset.id)", title: preset.name, detail: "Saved look", symbol: "bookmark.fill",
                                 kind: .action(destructive: false) { [weak self] in self?.applySavedPreset(preset) },
                                 option: PanelRow.Option(label: "Rename preset") { [weak self] in self?.renameSavedPreset(preset) }))
            rows.append(PanelRow(id: "delete-preset-\(preset.id)", title: "Delete preset: \(preset.name)", symbol: "bookmark.slash",
                                 kind: .action(destructive: false) { [weak self] in self?.deleteSavedPreset(preset) }))
        }
        rows.append(PanelRow(id: "studioReset", title: T.text(.studioResetAll), detail: T.text(.themeGalleryRestore), symbol: "arrow.counterclockwise", kind: .action(destructive: false) { [weak self] in
            guard let self, let design = self.activeDesign else { return }
            self.resetDesign(design)
        }))
        return rows
    }

    private func editAppearance(_ change: (inout ThemeAppearance) -> Void) {
        guard let design = activeDesign else { return }
        var appearance = design.resolvedAppearance
        change(&appearance)
        edit { $0.appearance = appearance }
    }

    private func stepperRow(_ id: String, _ title: String, _ value: Int, _ range: ClosedRange<Int>, _ step: Int,
                            _ format: @escaping (Int) -> String,
                            _ set: @escaping (inout ThemeAppearance, Int) -> Void, cycle: Int? = nil) -> PanelRow {
        PanelRow(id: id, title: title, kind: .stepper(value: value, range: range, step: step, format: { format($0) }) { [weak self] next in
            self?.editAppearance { set(&$0, next) }
        }, cycle: cycle, typable: true)
    }

    private func colourRow(_ id: String, _ title: String, _ value: String, _ key: WritableKeyPath<ThemeColors, String>,
                           _ symbol: String) -> PanelRow {
        PanelRow(id: id, title: title, detail: value, symbol: symbol, kind: .text(value) { [weak self] text in
            let hex = text.trimmingCharacters(in: .whitespacesAndNewlines).uppercased()
            guard ThemeDesign.validHex(hex) else { return }
            self?.editAppearance { $0.colors[keyPath: key] = hex }
        }, option: PanelRow.Option(label: "Pick a colour") { [weak self] in self?.pickColour(key) }, typable: false)
    }

    private func pickColour(_ key: WritableKeyPath<ThemeColors, String>) {
        guard let design = activeDesign else { return }
        let hex = design.resolvedAppearance.colors[keyPath: key]
        let panel = NSColorPanel.shared
        if let rgb = ThemeDesign.rgb(hex) {
            panel.color = NSColor(srgbRed: CGFloat(rgb.x), green: CGFloat(rgb.y), blue: CGFloat(rgb.z), alpha: 1)
        }
        panel.setTarget(ColorPanelTarget.shared)
        panel.setAction(#selector(ColorPanelTarget.changed(_:)))
        ColorPanelTarget.shared.handler = { [weak self] colour in
            guard let converted = colour.usingColorSpace(.sRGB) else { return }
            let chosen = ThemeDesign.hex(SIMD3(Float(converted.redComponent), Float(converted.greenComponent), Float(converted.blueComponent)))
            self?.editAppearance { $0.colors[keyPath: key] = chosen }
        }
        panel.orderFront(nil)
    }

    private func backgroundName(_ kind: ThemeBackgroundKind) -> String {
        switch kind {
        case .theme: return "Theme"
        case .solid: return "Solid"
        case .gradient: return "Gradient"
        case .animatedGradient: return "Animated gradient"
        case .atmosphere: return "Atmosphere"
        case .aurora: return "Aurora"
        case .particles: return "Particles"
        case .abstract: return "Abstract"
        }
    }

    // MARK: Studio

    /// The Studio on the theme in use; a built-in one is copied into a new theme first.
    func openStudio() {
        if activeDesign == nil {
            let (deep, middle, bright) = preferences.theme.palette
            let accent = NSColor(preferences.accentColor).usingColorSpace(.sRGB) ?? .systemBlue
            let design = ThemeDesign(name: T.text(.newThemeName), author: preferences.profileName, style: preferences.theme.rawValue,
                                     deep: ThemeDesign.hex(deep), middle: ThemeDesign.hex(middle), bright: ThemeDesign.hex(bright),
                                     accent: ThemeDesign.hex(SIMD3(Float(accent.redComponent), Float(accent.greenComponent), Float(accent.blueComponent))),
                                     appearance: .defaults(for: preferences.theme))
            guard let saved = try? themes.save(design, background: nil, music: nil) else { return show(T.text(.themeSaveFailed), symbol: "exclamationmark.triangle.fill") }
            reloadDesigns()
            preferences.customTheme = saved.id
        }
        open(.studio)
    }

    /// Changes the theme in use and saves it at once, so the launcher behind the Studio shows it.
    func edit(_ change: (inout ThemeDesign) -> Void) {
        guard var design = activeDesign else { return }
        let before = design
        change(&design)
        guard design != before, let saved = try? themes.save(design, background: nil, music: nil) else { return }
        // A file taken off goes from the theme's folder too.
        for (old, new) in [(before.background, saved.background), (before.music, saved.music)] where old != nil && new == nil {
            if let file = themes.file(old, of: before) { try? FileManager.default.removeItem(at: file) }
        }
        if let index = designs.firstIndex(where: { $0.id == saved.id }) { designs[index] = saved }
    }

    private func turn(_ change: (inout ThemeKnobs) -> Void) {
        guard let design = activeDesign else { return }
        var knobs = ThemeKnobs(design)
        change(&knobs)
        edit { knobs.apply(to: &$0) }
    }

    func chooseThemeFile(music: Bool) {
        guard let design = activeDesign else { return }
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowedContentTypes = music ? [.audio] : [.image, .movie]
        panel.prompt = T.text(.chooseFile)
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            let saved = try themes.save(design, background: music ? nil : url, music: music ? url : nil)
            if let index = designs.firstIndex(where: { $0.id == saved.id }) { designs[index] = saved }
        } catch {
            show(T.text(.themeSaveFailed), symbol: "exclamationmark.triangle.fill")
        }
    }

    @discardableResult
    func export(_ design: ThemeDesign) -> URL? {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "\(design.name).\(ThemeDesign.fileExtension)"
        if let type = UTType(filenameExtension: ThemeDesign.fileExtension) { panel.allowedContentTypes = [type] }
        guard panel.runModal() == .OK, let url = panel.url else { return nil }
        do {
            try themes.export(design, to: url)
            show(T.text(.themeSaved), symbol: "checkmark.circle.fill")
            return url
        } catch {
            show(T.text(.themeSaveFailed), symbol: "exclamationmark.triangle.fill")
            return nil
        }
    }

    /// Saves the theme as a file and opens the page it is sent to the Hub from.
    func share(_ design: ThemeDesign) {
        // Signed in to Elvora: straight onto its Hub.
        if togetherUser != nil { return shareOnHub(design) }
        guard let file = export(design) else { return }
        NSWorkspace.shared.activateFileViewerSelecting([file])
        var page = URLComponents(url: ThemeHub.shareURL, resolvingAgainstBaseURL: false)
        let items = (page?.queryItems ?? []).map { $0.name == "title" ? URLQueryItem(name: "title", value: "Theme: \(design.name)") : $0 }
        page?.queryItems = items
        if let url = page?.url { NSWorkspace.shared.open(url) }
        show(T.text(.themeShareNext), symbol: "square.and.arrow.up")
    }

    func deleteDesign(_ design: ThemeDesign) {
        try? themes.remove(design.id)
        reloadDesigns()
        if preferences.customTheme == design.id { preferences.customTheme = nil }
        Sounds.shared.play(.back)
        withAnimation(Motion.overlay) { open(.themes) }
    }

    // MARK: Installing

    func chooseThemeFile() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        if let type = UTType(filenameExtension: ThemeDesign.fileExtension) { panel.allowedContentTypes = [type] }
        panel.prompt = T.text(.chooseFile)
        guard panel.runModal() == .OK, let url = panel.url else { return }
        installTheme(url)
    }

    /// A theme file from Finder, a download or the Install row: installed and used.
    func installTheme(_ file: URL) {
        do {
            let design = try themes.install(file)
            reloadDesigns()
            activate(design)
            show(T.format(.themeInstalled, design.name), symbol: "paintpalette.fill")
        } catch {
            show(T.text(.themeInstallFailed), symbol: "exclamationmark.triangle.fill")
        }
    }

    func loadHub(again: Bool = false) {
        switch hub {
        case .loading: return
        case .loaded where !again: return
        default: break
        }
        hub = .loading
        Task {
            do {
                let shared = try await ThemeHub.themes(from: self.hubBases)
                withAnimation(Motion.overlay) { self.hub = .loaded(shared) }
            } catch {
                withAnimation(Motion.overlay) { self.hub = .failed }
            }
        }
    }

    func installFromHub(_ theme: ThemeHub.Theme) {
        show(T.format(.themeDownloading, theme.name), symbol: "arrow.down.circle")
        Task {
            do {
                let design = try await ThemeHub.install(theme, into: themes)
                reloadDesigns()
                activate(design)
                show(T.format(.themeInstalled, design.name), symbol: "paintpalette.fill")
            } catch {
                show(T.text(.themeInstallFailed), symbol: "exclamationmark.triangle.fill")
            }
        }
    }
}

extension ThemeKnobs {
    /// A press of − or + on the Studio's hue and accent: the wheel in 18 presses.
    static let hueStep = 20
}
