import ElvoraCore
import AppKit
import SwiftUI

/// Settings → Engine: ARCANE, the native Rust engine, is the only engine. The toolkit picker,
/// GitHub engine downloads and the custom/Git engine folder are no longer offered, and a saved
/// choice of any other engine is ignored.
extension AppModel {
    // MARK: Choosing

    /// ARCANE is the only engine offered; an install unlocked with another engine keeps
    /// resolving to it, so its rebuilds and saves still find the engine that made them.
    func engineChoice(for game: Game) -> EngineChoice {
        EngineChoice.resolve(game: settings(for: game).engine, default: preferences.engine)
    }

    var defaultEngine: EngineChoice { EngineChoice(stored: preferences.engine) }

    /// No engine at hand: games can be listed, but not unlocked.
    var needsEngine: Bool { builtInToolkit == nil && customToolkit == nil && installedToolkits.isEmpty }

    /// The toolkit that unlocks the game now.
    func toolkit(for game: Game) -> Toolkit? {
        engineChoice(for: game).toolkit(builtIn: builtInToolkit, custom: customToolkit, installed: installedToolkits)
    }

    /// The version of that toolkit, without touching the disk for a downloaded one.
    func engineVersion(for game: Game) -> String? {
        engineVersion(of: engineChoice(for: game))
    }

    func engineVersion(of choice: EngineChoice) -> String? {
        switch choice {
        case .builtIn: return builtInToolkit?.version ?? installedToolkits.first?.version
        case .custom: return (customToolkit ?? builtInToolkit ?? installedToolkits.first?.toolkit)?.version
        case .downloaded(let version): return installedToolkits.first { $0.version == version }?.version ?? builtInToolkit?.version ?? installedToolkits.first?.version
        }
    }

    /// The downloaded versions chosen somewhere: as the default or by a game.
    var enginesInUse: Set<String> {
        var used = Set<String>()
        if case .downloaded(let version) = defaultEngine { used.insert(version) }
        // With no built-in toolkit the newest downloaded one is the fallback default: it stays.
        if builtInToolkit == nil, let fallback = installedToolkits.first { used.insert(fallback.version) }
        for settings in preferences.games.values {
            if case .downloaded(let version) = EngineChoice(stored: settings.engine), settings.engine != nil { used.insert(version) }
        }
        return used
    }

    // MARK: Loading and downloading

    /// The downloaded toolkits, the catalogue as last seen and the custom folder, from disk.
    func loadEngines() {
        installedToolkits = toolkitStore.installed()
        if let cached = toolkitStore.cachedCatalogue() {
            engineCatalogue = cached.entries
            engineChecked = cached.checked
        }
        loadCustomToolkit()
    }

    /// A folder without version.txt is named by hashing it, so it is read off the main thread.
    func loadCustomToolkit() {
        guard let path = preferences.customToolkit else { customToolkit = nil; return }
        Task.detached(priority: .utility) {
            let root = URL(fileURLWithPath: path)
            let toolkit = Toolkit.layoutProblem(at: root) == nil ? Toolkit(root: root) : nil
            await MainActor.run { if self.preferences.customToolkit == path { self.customToolkit = toolkit } }
        }
    }

    /// Asks GitHub for the releases' toolkits; on its own at most every half hour and only while
    /// update checks are on, `told` (the Check for Engines row) at once, saying when GitHub did
    /// not answer.
    func refreshEngines(told: Bool = false) {
        guard persists, !checkingEngines else { return }
        if !told, preferences.checkUpdates == false { return }
        if !told, !engineOffline, let checked = engineChecked, Date().timeIntervalSince(checked) < 30 * 60 { return }
        checkingEngines = true
        let store = toolkitStore
        Task { @MainActor in
            let found = await EngineCatalogue.fetch()
            self.checkingEngines = false
            if let found {
                let now = Date()
                self.engineCatalogue = found
                self.engineChecked = now
                self.engineOffline = false
                store.saveCatalogue(found, checked: now)
            } else {
                self.engineOffline = true
                if told { self.show(TE.text(.engineCheckFailed), symbol: "wifi.exclamationmark") }
            }
        }
    }

    /// `allowUnsigned`: the user chose an older unsigned release under its warning.
    func downloadEngine(_ entry: EngineCatalogue.Entry, allowUnsigned: Bool = false) {
        guard engineDownloads[entry.release] == nil else { return }
        if entry.trust == .unsignedRefused { return show(TE.text(.engineUnsignedRefusedDetail), symbol: "xmark.shield.fill") }
        engineDownloads[entry.release] = 0
        engineFailures[entry.release] = nil
        let store = toolkitStore
        let current = AppModel.runningVersion
        Task { @MainActor in
            do {
                let installed = try await store.download(entry, launcherVersion: current, allowUnsigned: allowUnsigned) { fraction in
                    Task { @MainActor in if self.engineDownloads[entry.release] != nil { self.engineDownloads[entry.release] = fraction } }
                }
                self.engineDownloads[entry.release] = nil
                self.installedToolkits = store.installed()
                Sounds.shared.play(.unlocked)
                let unsigned = entry.trust != .signed
                self.show(TE.format(unsigned ? .engineUnsignedReady : .engineReady, Toolkit.shortVersion(installed.version)),
                          symbol: unsigned ? "exclamationmark.shield.fill" : "checkmark.seal.fill")
            } catch {
                // Said on the release's row until the next try, not only in a notice that goes.
                self.engineFailures[entry.release] = (self.engineDownloads[entry.release] ?? 0, error.localizedDescription)
                self.engineDownloads[entry.release] = nil
                self.show(TE.text(.engineDownloadFailed) + ": " + error.localizedDescription, symbol: "exclamationmark.triangle.fill")
            }
        }
    }

    func deleteEngine(_ version: String) {
        guard !enginesInUse.contains(version) else { return show(TE.text(.engineInUseNoDelete), symbol: "exclamationmark.triangle.fill") }
        try? toolkitStore.remove(version: version)
        installedToolkits = toolkitStore.installed()
        show(TE.format(.engineDeleted, Toolkit.shortVersion(version)), symbol: "trash")
    }

    func deleteUnusedEngines() {
        let removed = toolkitStore.removeUnused(keeping: enginesInUse)
        installedToolkits = toolkitStore.installed()
        show(removed.isEmpty ? TE.text(.engineNothingUnused) : TE.format(.engineDeleted, removed.map(Toolkit.shortVersion).joined(separator: ", ")), symbol: "trash")
    }

    func chooseEngineFolder() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        panel.prompt = TE.text(.engineFolderPick)
        guard panel.runModal() == .OK, let url = panel.url else { return }
        if let problem = Toolkit.layoutProblem(at: url) {
            // A checkout of the engine's source: Update from Git builds it (EngineGitPanel.swift).
            if let checkout = EngineCheckout.at(url) { return useEngineCheckout(checkout) }
            return show(TE.format(.engineFolderInvalid, problem), symbol: "exclamationmark.triangle.fill")
        }
        preferences.engineCheckout = nil
        preferences.customToolkit = url.path
        loadCustomToolkit()
        show(TE.format(.engineFolderUsed, url.abbreviatedPath), symbol: "folder.badge.gearshape")
    }

    func forgetEngineFolder() {
        preferences.engineCheckout = nil
        engineGit = EngineGitState()
        preferences.customToolkit = nil
        customToolkit = nil
    }

    // MARK: Rows

    /// Settings → Engine: ARCANE is the only engine. The value is the version of the engine built
    /// into this copy of the launcher, so the row reports what the app actually carries.
    func engineRows() -> [PanelRow] {
        [PanelRow(id: "engineArcane", title: "ARCANE", detail: TE.text(.engineArcaneDetail), symbol: "gearshape.2",
                  kind: .info(ArcaneEngine.version ?? "—"))]
    }

    /// Fills the engine picker without the disk or GitHub (offscreen previews).
    func previewEngines(installed: [InstalledToolkit], catalogue: [EngineCatalogue.Entry], checked: Date?, downloads: [String: Double] = [:], custom: Toolkit? = nil) {
        installedToolkits = installed
        engineCatalogue = catalogue
        engineChecked = checked
        engineDownloads = downloads
        customToolkit = custom
    }
}

private extension String {
    var nilIfEmpty: String? { isEmpty ? nil : self }
}
