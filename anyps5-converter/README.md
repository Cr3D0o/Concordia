# AnyPS5 Converter (native macOS app)

The AnyPS5 web converter as a native macOS app. The screens in `ui/` are the original web converter's, unchanged
(copied from `demo/web` of the AnyPS5 repository). Everything behind them is Rust: reading a dump (zip or folder),
checking it, downloading and verifying the release libraries, running the native relinker, and writing the output
zip or folder. `ui/bridge.js` stands in for the browser's worker, file pickers and save dialogs.

## Build and test

    cargo test
    scripts/bundle.sh [path/to/relinker]

`scripts/bundle.sh` writes `dist/AnyPS5 Converter.app` with the relinker in `Contents/Resources`, ad-hoc signed.
The relinker is the AnyPS5 command-line program built with `-DANYPS5_RELINKER_ONLY=ON`. For `cargo run`, point
`ANYPS5_RELINKER` at it.

## Layout

- `src/main.rs`: window, web view, custom `anyps5://` protocol, native dialogs.
- `src/converter/archive.rs`: dump inspection and conversion input.
- `src/converter/job.rs`: worker messages (`inspect`, `convert`) and the relinker run.
- `src/converter/package.rs`: output assembly.
- `src/converter/libraries.rs`: release manifest, download and checksum.
- `ui/`: the web screens.
