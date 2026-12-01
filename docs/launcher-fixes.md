# Swift launcher fixes (Elvora-ARM, tools/macos/launcher)

Written against the upstream project's main branch (d3e6be2b80). Each had a unit test that passed on macOS 27.2.1 (Apple M3).
The sources now live in `elvora-launcher/`; the exact changes are kept below for reference.

## 1. A fatal host signal is a crash, not "closed normally"

`Sources/ElvoraCore/Diagnosis.swift`, in `read(session:crashReport:)`, before the crash-report check:

```swift
if let signal = fatalHostSignal(in: session) { return .crashed(signal) }
```

and the helper:

```swift
static func fatalHostSignal(in session: String) -> String? {
    let pattern = #"^\[fatal\] host signal (\d+)(?: \((SIG[A-Z]+)\))? that no handler takes ends the game: address (0x[0-9a-fA-F]+), instruction (0x[0-9a-fA-F]+)((?: \([^)\n]*\))?)"#
    guard let expression = try? NSRegularExpression(pattern: pattern, options: [.anchorsMatchLines]),
          let match = expression.matches(in: session, range: NSRange(session.startIndex..., in: session)).last, match.numberOfRanges == 6 else { return nil }
    func group(_ index: Int) -> String {
        Range(match.range(at: index), in: session).map { String(session[$0]) } ?? ""
    }
    let name = group(2).isEmpty ? "signal \(group(1))" : group(2)
    return "\(name) at address \(group(3)), instruction \(group(4))\(group(5))"
}
```

Test (`CrashReportTests`): a log ending `[fatal] host signal 10 (SIGBUS) that no handler takes ends the game: address 0x86c0811fe0, instruction 0x14173a4ee (eboot+0x9564ee)`
reads as `.crashed("SIGBUS at address 0x86c0811fe0, instruction 0x14173a4ee (eboot+0x9564ee)")`; `(no image)`, an unnamed signal, the last of two lines, and prose that only mentions the text (nil) are covered too.

## 2. The launcher stays open while a game starts or plays

With "Hide the launcher while a game runs" on and the launcher full screen, hiding its window counted as the last window closing,
`applicationShouldTerminateAfterLastWindowClosed` returned `true`, and the quit closed the game. `Sources/Elvora/AppModel.swift` (the branch this upstream version carried has since been removed):

```swift
static var gameActive: (() -> Bool)?
```

set next to `AppModel.terminateAsks = ...`:

```swift
AppModel.gameActive = { [weak self] in
    guard let self else { return false }
    return self.running != nil || self.starting != nil
}
```

`Sources/Elvora/ElvoraApp.swift`:

```swift
func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
    MainActor.assumeIsolated { AppModel.gameActive?() != true }
}
```

Test (`Tests/ElvoraTests/StayOpenWhileGameRunsTests.swift`): with `AppModel.gameActive` nil or `{ false }` the delegate returns true; with `{ true }` it returns false.

## 3. A refused read no longer stalls the launch script for minutes

`Sources/ElvoraCore/Installer.swift`: `public static let readWaitTries = 600` becomes `15`. A pending macOS prompt blocks the read and costs no tries;
only a read refused outright counts them (seen with the games folder on an exFAT drive, where the shell is refused and no prompt follows).
Test (`LaunchScriptTests`): with the probe file unreadable the script still starts the game in under 15 seconds (3.3 s measured).

## Patching an installed launcher binary in place (build 6667cd4b78, arm64)

`readWaitTries` 600 to 15: at file offset `0x7e1214` the `mov w2, #600` (`024b8052`) becomes `mov w2, #15` (`e2018052`);
getter at `0x7e6c3c` (`004b8052` to `e0018052`); stored value at `0xe56f88` (`5802000000000000` to `0f00000000000000`). Re-sign with `codesign --force -s -`.
