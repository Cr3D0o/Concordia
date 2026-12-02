# Theme system

Elvora's theme is more than a colour preset. A theme is one declarative `ThemeDesign` with a
background family, a five-colour palette, and an optional versioned `ThemeAppearance` recipe that
the shared component tokens consume.

## Layers

| Layer | Type | Where |
| --- | --- | --- |
| Background family | `LookStyle` (`Theme`) | `Sources/ElvoraCore/Themes/LookStyle.swift` |
| Background palette | `deep`, `middle`, `bright` | `ThemeDesign` |
| Accent | one hex colour plus recipe accent mode | `ThemeDesign`, `ThemeColors` |
| Component recipe | `ThemeAppearance` | `Sources/ElvoraCore/Themes/ThemeDesign.swift` |
| Shared component tokens | `ThemeTokens` | `Sources/Elvora/ThemeTokens.swift` |
| Background shader | `BackgroundRenderer.swift` | one Metal pass, new families and grading uniforms |
| Gallery and trial | `ThemeGalleryView`, `AppModel.themePreview` | `Sources/Elvora/ThemeGallery.swift`, `AppModel.swift` |
| Studio | `studioRows()` and `appearanceRows()` | `Sources/Elvora/ThemesPanel.swift` |

The four historical looks keep their raw values: Cosmic `0`, Aurora `1`, Sunset `2`, Glass `3`.
The newer looks append at `4…15`, so saved preferences and old theme files keep their choices.

## Built-ins

The collection is curated for different moods rather than being recoloured copies:

| # | Theme | Family | Character |
| --- | --- | --- | --- |
| 0 | Cosmic | cosmic | AMOLED black, graphite, restrained silver |
| 1 | Aurora | aurora | deep teal, emerald, mint light |
| 2 | Sunset | sunset | burgundy, warm red, burnt orange |
| 3 | Glass | glass | layered frosted ice, cool blue, Liquid Glass when available |
| 4 | Obsidian | cosmic | near-black, high contrast, almost no glow |
| 5 | Neon Tokyo | neon | charcoal, cyan and magenta street light |
| 6 | Deep Ocean | ocean | midnight navy, ocean blue, turquoise |
| 7 | Ember | sunset family | charcoal, amber, copper |
| 8 | Phantom | cosmic family | purple-black, soft violet |
| 9 | Tactical | tactical | olive slate, muted amber HUD marks |
| 10 | Nordic | aurora family | cool grey, frosted white, pale blue |
| 11 | Whiteout | whiteout | bright snowfield, smoked glass, controlled contrast |
| 12 | Synthwave | neon family | deep purple, pink and orange |
| 13 | Carbon | cosmic family | industrial graphite and steel |
| 14 | Crimson | cosmic family | black, deep crimson, controlled glow |
| 15 | Arctic | aurora family | midnight pine, smoked glass, pale ice blue |

`ThemeAppearance.defaults(for:)` derives component defaults from each palette, so a Studio copy
starts coherent instead of blue over every background.

## Appearance recipe

`ThemeAppearance` contains:

- `colors` — secondary accent, surface, card, border, text, muted text, glow, selection, accent mode.
- `background` — kind (`theme`, `solid`, `gradient`, `animatedGradient`, `atmosphere`, `aurora`,
  `particles`, `abstract`), optional gradient top/bottom colours, brightness, saturation, blur,
  opacity, speed, intensity, vignette, gradient angle, particle density, contrast overlay.
- `effects` — preset, glow, blur, transparency, shadow, border, depth.
- `surfaces` — solid/soft/glass/frosted/elevated/outlined/minimal, corner radius, panel and card
  opacity, border width and opacity, shadow.
- `layout` — density, tile scale, spacing, hero scale, metadata/title/hero-info visibility.
- `typography` — interface, title and metadata scale, system/rounded/serif/monospaced face,
  weight, contrast.
- `motion` — preset, enabled, intensity, speed, hover and background multipliers.

Every field decodes with a default. An old `theme.json` with only the original five colours opens
with a matching recipe; no saved theme is lost because a newer field is missing. `normalized()`
validates colours, replaces invalid ones, clamps numbers, strips metadata to safe lengths and
repairs the style number. Imported themes are declarative data: the reader never evaluates
scripts, shell commands, paths or executable content, and `ThemeLibrary` accepts only plain file
names for backgrounds and music.

## Previews and applying

`AppModel.themePreview` is either a built-in `Theme` or a `ThemeDesign`. `displayedDesign`,
`displayedStyle` and `appearance` read it, so the home screen behind the gallery and the shared
tokens react immediately. Nothing is written to preferences until “Use this theme” runs;
`cancelThemePreview()` returns to the saved choice. Gallery cards and the large hero use
`ThemePreviewScene`, a miniature of the real home drawn with the theme's own `ThemeTokens` — the
same hierarchy, surfaces, type and background grade, not a swatch-only mock. The gallery shell
uses a fixed dark console palette, so browsing does not repaint the room each time a theme is
tried; the theme's own backdrop stays behind it.

`ThemePreviewCache` renders 720×405 stills on demand and caches them by theme id/version/style,
palette and the complete background grade (family, colours, brightness, saturation, blur,
opacity, speed, intensity, vignette, angle, particles and contrast). The offscreen preview
renderer avoids scroll views and lazy grids (they do not lay out in `ImageRenderer`); the live
gallery keeps the vertical scroll. Both use the same four-column card layout.

Keyboard in the gallery: arrows try previous/next theme, Select applies the trial, Back ends a
trial or leaves. Mouse: a card previews; the hero's Use this theme applies or its Stop preview
cancels.

## Studio

`openStudio()` copies the active built-in into a custom theme before editing, so a built-in is
never overwritten. The Studio is organised in sections: Colours, Background, Effects, Surfaces,
Layout, Motion, Typography and Advanced. Hex fields validate before writing; steppers clamp to
the ranges in `normalized()`. Quick recipes (`ThemePreset`) change related properties together:
Minimal, Cinematic, Immersive, Neon, Clean, Performance, Glass and High Contrast.

The user's own recipes are stored by `SavedThemePresetStore` in `UserDefaults` as appearance data,
not theme files. The Studio's preset rows save the current recipe under a prompted name, apply a
saved preset, renames it with △ and removes it with its own row. Applying a saved recipe never
rewrites the theme until the normal Studio edit is saved.

Gallery actions are custom-theme management: customise, duplicate, export and delete. Rename is
the Studio's name field. Import uses the existing `.elvoratheme` package flow; the Hub keeps its
repository distribution and install/update states.

## Persistence and compatibility

`ThemeLibrary.save` normalises before writing, and `ThemeDesign.normalized()` sets
`appearance.version` to `ThemeDesign.currentVersion`. Theme ids are plain names, never paths.
Existing custom ids, preferences and packages remain valid. Unknown newer values fall back to
sane defaults instead of destroying the rest of the file.

## Performance and accessibility

- Background grading and particle work stay in one fragment pass; the renderer pauses when the
  window is inactive, a game is running, Reduce Motion is on, or the app is dimmed.
- The Performance preset disables glow, blur, animation and particles while keeping the theme's
  palette and surfaces. Background speed is multiplied by the motion recipe.
- `ThemeTokens` reads the active recipe once per root view and injects it through the environment,
  rather than each component recomputing gradients.
- Reduce Motion sets `Motion.reduced`; Reduce Transparency keeps the existing solid Glass path.
- Whiteout keeps a bright field but uses smoked panels and a legibility scrim where shared views
  still draw white type, so its contrast stays usable. Its gallery recipe shows the light ink
  variant.
- All controls remain keyboard reachable; the gallery has its own arrows/Select/Back handling.

## Tests

- `Tests/ElvoraCoreTests/LookStyleTests.swift` — historical raw values, 16 distinct palettes,
  old-file defaults, hostile recipe clamping and surface/text contrast.
- `Tests/ElvoraCoreTests/ThemeLibraryTests.swift` — package round trip, path rejection, package
  index and removal.
- `Tests/ElvoraTests/FirstStartTests.swift` — all 16 cards fit the first-start window and draw.
- `Tests/ElvoraTests/ThemeGalleryTests.swift` — every built-in preview resolves to the applied
  recipe, and the preview cache key covers the whole background grade.
- `Elvora --render-preview <out> <games>` — offscreen home, gallery, Studio and onboarding stills.
