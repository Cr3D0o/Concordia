# ARCAS baseline — external Toolkit measurements

ARCAS is the Rust validation foundation measured below; its name and boundary are defined once in
[README.md](../README.md#identity-and-boundary). The installed target keeps the name **Toolkit**.

Only measurements actually observed are listed. No conversion throughput, game frame rate or
CPU/JIT number is claimed.

## Machine and build

| Item | Value |
| --- | --- |
| Mac | `Mac15,3`, Apple M3, 8 GiB |
| OS | macOS 27.2.1, build 26B131 |
| Architecture | arm64 |
| Rosetta 2 | present (`arch -x86_64 /usr/bin/true` exits 0) |
| Test date | 2026-12-03 |
| Target | `0.2.42-arm-nightly.20261123.1-d035bffef36c` |
| Toolkit path | `~/Library/Application Support/Elvora/Toolkits/0.2.42-arm-nightly.20261123.1-d035bffef36c` |
| Relinker | x86-64 Mach-O, 1,975,112 bytes |
| Relinker SHA-256 | `50970ae6a419075e965e269fea1e5448a13800eb955438a0529179c9c8a71741` |
| Game / title | none for the toolkit; no PS5 ELF or game dump is in the workspace |
| Graphics / audio | not exercised |

The toolkit manifest contains 419 hashed files plus `toolkit.json` itself. There were 413
`libs/*.prx` files totaling 151,389,452 bytes; the installed tree was 159 MB. A whole-tree audit
found exactly 420 files, zero unmanifested files and zero missing files.

## Old toolkit startup

The old relinker was invoked ten times per mode with stdout/stderr discarded, using
`time.perf_counter()` around `subprocess.run`. These are process startup/argument-handling
measurements, not conversion measurements.

| Invocation | Runs | Min | Median | Max |
| --- | ---: | ---: | ---: | ---: |
| `relinker --version` | 10 | 4.689 ms | 5.023 ms | 26.634 ms |
| `relinker --help` | 10 | 4.726 ms | 4.815 ms | 5.461 ms |

A single `/usr/bin/time -l relinker --version` run reported 3,399,680 bytes maximum resident set
size. `/usr/bin/time -p` has centisecond resolution and showed a cold first run near 0.82 s followed
by rounded `0.00` runs; the `perf_counter` table above is the usable view.

The old `relinker` runs under Rosetta 2 on this arm64 Mac.

## ARCAS validator

Release build, after one warmup:

| Operation | Runs | Result |
| --- | ---: | --- |
| `arcas bench <kit> --iterations 10` | 10 | 1.517 ms per inspection (1.887 ms in the independent rerun) |
| `arcas bench <kit> --full --iterations 3` | 3 | 338.373 ms per inspection (348.630 ms in the rerun), 419 files hashed |
| `arcas inspect <kit> --full` | 1 | valid, 419/419 hashes matched |

The light inspection walks all 420 files, checks every manifest name, rejects extra files and
links, checks layout and parses the manifest; it reads `version.txt` and `toolkit.json`, but does
not hash the listed binaries. The full inspection also hashes every manifest file. Timing varies
by a few percent between runs. This is **not** a faster-relinker claim: it is validation, while the
old startup row is a different operation.

## Launcher compatibility

The real toolkit reports `minimumLauncher: 0.2.15`.

```sh
arcas inspect "$ELVORA_TOOLKIT" --launcher 0.1.16
# exit 1:
# {"error":"the toolkit needs launcher 0.2.15 or newer, but this launcher is 0.1.16","valid":false}

arcas inspect "$ELVORA_TOOLKIT" --launcher 0.2.15
# exit 0 and valid:true

arcas inspect "$ELVORA_TOOLKIT" --launcher dev
# exit 0: the launcher's Updates.isNewer cannot compare dev, so it does not block

arcas inspect "$ELVORA_TOOLKIT" --launcher 0.2.15-nightly.20261123.1
# exit 1: a nightly is older than its release
```

This reproduces the app's minimum-version rule, including nightly/build ordering and the unreadable
`dev` case. It is not an endorsement that the current app can install the toolkit; `ToolkitStore`
would reject the newer minimum, and the bundle currently has no toolkit. `valid:true` is manifest
consistency, not a signature or authenticity check.

## Correctness and regression checks

```sh
cd arcas
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Observed: formatting and Clippy clean; **31 tests passed, 0 failed** (27 core contract tests and 4
CLI tests). The core tests cover valid layout,
full hashing, tampered files, version/manifest disagreement, accepted formats 0/1 and rejected
format 2, optional engine
metadata, minimum launcher, nightly/git-describe/dev ordering, unsafe paths, missing entries,
missing files, bad hashes, missing/empty libs, unexecutable relinker, symlinks, extra files, missing
manifest and missing `version.txt`.

## Not measured, and why

| Metric | Status |
| --- | --- |
| Relink wall time / throughput | Not measured: no PS5 executable or lawful test fixture, and no toolkit conversion source |
| Old vs new relink output | Blocked: no Rust relinker exists |
| Relinked title startup / frames | Not measured: no game run; no graphics path |
| CPU guest instructions/s | Not applicable to the toolkit; ARCANE interpreter numbers are separate |
| GPU frame time, Metal resources | Not applicable/not implemented in the toolkit |
| Audio latency, input, filesystem I/O | Not applicable/not implemented in the toolkit |
| Thread scheduling | No toolkit scheduler; ARCANE has guest host threads |
| Memory peak during conversion | Not measured because conversion was not run |
| Crash/stability rate | Not measured |

The only real title available under `/Volumes/T7 Shield/PS5/GTA6` is the Xbox PE
`game_scarlett_master.exe`; it is not input for this PS5 relinker. No game file was modified.

## Reproduce

```sh
KIT="$HOME/Library/Application Support/Elvora/Toolkits/0.2.42-arm-nightly.20261123.1-d035bffef36c"

# Old toolkit process baseline (10 runs each; use Python, not /usr/bin/time -p, for precision)
python3 - "$KIT/relinker" <<'PY'
import statistics, subprocess, sys, time
for arg in ("--version", "--help"):
    samples=[]
    for _ in range(10):
        start=time.perf_counter()
        subprocess.run([sys.argv[1], arg], check=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        samples.append((time.perf_counter()-start)*1000)
    print(arg, "min/median/max ms:", min(samples), statistics.median(samples), max(samples))
PY

cd arcas
cargo run --release -p arcas -- inspect "$KIT" --full
cargo run --release -p arcas -- bench "$KIT" --iterations 10
cargo run --release -p arcas -- bench "$KIT" --full --iterations 3
```

## Test inventory

`cargo test --workspace` runs **31** tests: 27 core contract tests and 4 CLI integration tests. The
suite covers manifest formats 0/1, optional `engineCommit`, local/non-numeric version labels,
full-tree extra-file and symlink rejection, traversal, tampered hashes, the real layout, launcher
nightly/build/`dev` ordering, minimum-launcher enforcement, missing manifests/files, an unexecutable
relinker, and CLI exit/JSON behavior. The 419-file real-toolkit check is performed separately because
it depends on the user's installed Application Support folder.
