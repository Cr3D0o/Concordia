# GTA6 package organisation and rename plan

Status: **completed 2026-12-03. The source tree was not moved, renamed, or modified; a verified
copy was published at `/Volumes/T7 Shield/PS5/GTA6-Organized`.**

Source: `/Volumes/T7 Shield/PS5/GTA6` (ExFAT, 1.6 TiB free at inspection).
Machine-readable inventory: [`gta6-package-manifest.tsv`](gta6-package-manifest.tsv) — 260 files,
224,001,733,126 bytes (208.6 GiB; `du` reports 209 GiB).

## Current layout

```text
/Volumes/T7 Shield/PS5/GTA6/
├── game_scarlett_master.exe              120,181,760 bytes
├── GTA6.Xbox.v1.0.2.1-CYBERLEEK/        209 GiB, the package root the title sees as G:\
│   ├── appdata0.rpf ... textures.rpf    12 top-level RPF archives
│   ├── pack/                            10 pack archives across 9 directories plus TTDB data
│   ├── data/ttdb/                       loose TTDB data
│   ├── *.dll                            16 runtime DLLs
│   ├── MicrosoftGame.Config, appxmanifest.xml, layout_*.xml, ...
│   └── ._*                              149 AppleDouble macOS metadata sidecars
└── ._game_scarlett_master.exe, ._GTA6...  top-level AppleDouble sidecars
```

The inventory contains:

| Category | Files |
|---|---:|
| AppleDouble `._*` metadata (not game data) | 151 |
| TTDB data (`data/ttdb` and pack-local copies) | 57 |
| RPF archives (12 top-level + 10 pack) | 22 |
| Runtime DLLs | 16 |
| Configuration/packaging files | 7 |
| Logo/splash PNGs | 5 |
| Title executable | 1 |
| `gameos.xvd` | 1 |
| **Total** | **260** |

All category counts except the metadata row are **non-sidecar** counts. AppleDouble files copy the
extensions of the real files (`.rpf`, `.dll`, `.ttpf`), so a naive extension count sees more. Use
`! -name '._*'` when checking; for example, the non-sidecar RPF count is:

```bash
src='/Volumes/T7 Shield/PS5/GTA6'
find "$src" -type f ! -name '._*' -name '*.rpf' | wc -l   # 22
```

The 22 archives are the twelve top-level names (`anim`, `appdata0`, `audio`, `common`, `data`,
`levels`, `movies`, `navmeshes`, `packs`, `script`, `shaders`, `textures`) and the ten pack
archives (`core_bvh4`, `core_licenses`, `core_restofworld`, `core_restofworld001`,
`shared_minigame000`, `shared_minigame000_bvh4`, `story000`, `story000_script`,
`story000_bvh4`, `story000_restofworld`).

The executable SHA-256 at inspection is
`e95020b2fa4a721db3df59fdecf75621730ac559d8835252f6c3b658d5a08993`.

## What must not be renamed

The package root is mapped to `G:\`. The loader finds that root in
`elvora-launcher/rust/engine/crates/arcane/src/main.rs:533` by checking the executable's parent
for `appdata0.rpf`, then one level of child directories. Therefore:

- `appdata0.rpf`, `common.rpf`, the other RPF basenames, `pack/<name>/<name>.rpf`, the DLL names,
  `MicrosoftGame.Config`, `data/ttdb/...`, and every other internal path must keep their exact
  names and relative locations.
- `game_scarlett_master.exe` must stay at the top level **beside** the package directory. Putting
  it in a child `Executable/` directory would make `locate_package_root` look inside that child,
  not in a sibling `Game/` directory, and the package would not be found without a code change.
- Moving all RPFs into a display-only `Archives/` tree would break `G:\` resolution. The organised
  tree must keep a complete package root.

## Proposed copy-only tree

```text
GTA6-Organized/
├── game_scarlett_master.exe      # same basename; top level beside Game/
└── Game/                         # exact game-data copy; source ._* omitted
    ├── appdata0.rpf
    ├── common.rpf
    ├── ... all other top-level RPFs
    ├── pack/                     # internal names and paths unchanged
    ├── data/ttdb/
    ├── *.dll
    └── configuration files
```

Only the **outer package directory** is renamed, from the release-style
`GTA6.Xbox.v1.0.2.1-CYBERLEEK` to `Game`. The executable basename is unchanged. No internal game
filename changes. AppleDouble sidecars are omitted; they are macOS metadata, not game data.
macOS may create fresh `._*` sidecars while writing the ExFAT destination; those are also metadata,
are ignored by the runtime and by the checks below.

## Rename map

| Original | Proposed in the copy | Action / reason |
|---|---|---|
| `GTA6.Xbox.v1.0.2.1-CYBERLEEK/` | `Game/` | Outer display name only; makes the package role obvious. Copy only. |
| `game_scarlett_master.exe` | `game_scarlett_master.exe` | Keep the basename and top-level position; loader input. |
| `GTA6.Xbox.v1.0.2.1-CYBERLEEK/._*` (149) | omit | AppleDouble metadata; not game data. |
| `._game_scarlett_master.exe`, `._GTA6...` | omit | AppleDouble metadata; not game data. |
| `anim.rpf`, `appdata0.rpf`, ..., `textures.rpf` | `Game/<same name>` | **No rename**; `G:\` root files. |
| `pack/core_bvh4/core_bvh4.rpf`, ... | `Game/pack/...` | **No rename**; pack mount paths. |
| `data/ttdb/...` | `Game/data/ttdb/...` | **No rename**; TTDB paths. |
| `*.dll`, `MicrosoftGame.Config`, `appxmanifest.xml`, ... | `Game/<same name>` | **No rename**; runtime/package inputs. |

The manifest records the exact original path, byte size, category, proposed path, and notes. It
deliberately lists **files only**; the one directory rename, `GTA6.Xbox.v1.0.2.1-CYBERLEEK/` to
`Game/`, is in the rename map above. In the current plan, only the outer package folder is
renamed; source metadata sidecars are omitted, and all 108 package files plus the top-level
executable (109 non-sidecar files in total) retain their basenames.

## Completed copy

The approved tree was created at `/Volumes/T7 Shield/PS5/GTA6-Organized`:

```text
GTA6-Organized/
├── game_scarlett_master.exe      120,181,760 bytes; byte-identical to source
└── Game/                         108 files, 42 directories, 223,880,932,870 bytes
```

All 108 package files and the executable were compared byte-for-byte with `cmp`; the total is
**224,001,114,630 bytes**, exactly the source's non-sidecar total. The file-name and directory sets
match exactly. The source's 151 AppleDouble sidecars were omitted, and the 151 destination
sidecars generated by macOS/ExFAT during the copy were removed before and after publication;
the final destination has **0** `._*` files. The source still has its 151 sidecars and all 108
package files. The temporary `GTA6-Organized.partial` path is gone.

The existing static runtime command recognizes the new layout:

```text
A PARSE: READY — PE32+ accepted, 11 sections
D IAT: PARTIAL — 155 bound, 4 partial, 428 unresolved across 68 modules
I ASSET: PARTIAL — 22 RPF packages, 17 PE files discovered read-only
```

It remains a static result: no archive is mounted, no graphics device exists and no frame is
rendered.

## Copy procedure (used for the completed copy)

This was the reviewable copy procedure. It required about 209 GiB free and left the original tree
untouched. The completed run used it into `GTA6-Organized.partial`, then ran the fail-closed
inventory and byte checks before `mv -n` to `GTA6-Organized`.

```bash
set -euo pipefail
src='/Volumes/T7 Shield/PS5/GTA6'
dst='/Volumes/T7 Shield/PS5/GTA6-Organized'
stage="${dst}.partial"
test ! -e "$dst"
test ! -e "$stage"

# Free-space preflight: non-sidecar bytes plus 10% headroom, in KiB.
need_bytes=$(find "$src" -type f ! -name '._*' -print0 \
  | xargs -0 stat -f '%z' | awk '{s+=$1} END {print s}')
need_kib=$(( (need_bytes + 1023) / 1024 ))
avail_kib=$(df -k '/Volumes/T7 Shield' | awk 'NR==2 {print $4}')
test "$avail_kib" -ge $(( need_kib + need_kib / 10 ))

mkdir -p "$stage/Game"
# Dry run first; repeat without --dry-run after reviewing the itemised output.
rsync -rt --no-perms --no-owner --no-group --dry-run --itemize-changes \
  --exclude='._*' \
  "$src/GTA6.Xbox.v1.0.2.1-CYBERLEEK/" "$stage/Game/"
rsync -rt --no-perms --no-owner --no-group --exclude='._*' \
  "$src/GTA6.Xbox.v1.0.2.1-CYBERLEEK/" "$stage/Game/"
cp "$src/game_scarlett_master.exe" "$stage/game_scarlett_master.exe"

# Verify before publishing the staged tree.
test "$(find "$stage/Game" -type f ! -name '._*' | wc -l | tr -d ' ')" -eq 108
test "$(find "$stage/Game" -type d | wc -l | tr -d ' ')" -eq 42
test -f "$stage/Game/appdata0.rpf"
test -d "$stage/Game/pack"
diff -u <(cd "$src/GTA6.Xbox.v1.0.2.1-CYBERLEEK/" && find . -type d | sort) \
  <(cd "$stage/Game" && find . -type d | sort)
cmp "$src/game_scarlett_master.exe" "$stage/game_scarlett_master.exe"
test ! -e "$dst"
mv -n "$stage" "$dst"
test -d "$dst/Game"
test ! -e "$stage"
test ! -e "$dst/$(basename "$stage")"
```

`-rt --no-perms --no-owner --no-group` copies the tree and timestamps without asking ExFAT to store
POSIX permissions or ownership. `--exclude='._*'` excludes the source AppleDouble sidecars at every level. It does not exclude any
RPF, DLL, TTDB, configuration, or media file. macOS can create new `._*` sidecars for the ExFAT
destination; those are metadata and do not count as game files. The original
`GTA6.Xbox.v1.0.2.1-CYBERLEEK` directory is not renamed, so the existing ARCANE command remains
valid. The copy goes to
`GTA6-Organized.partial` first; an interrupted run leaves that staging directory, not a
half-published `GTA6-Organized`. Remove the staging directory explicitly before retrying. The
final `mv -n` is a same-volume no-clobber rename, followed by checks that the staging path is gone
and that a pre-existing destination did not receive the staging directory. It is only reached
after the staging checks pass.

No source `._*` metadata is copied. macOS created destination-only `._*` sidecars while writing
ExFAT; they were removed from the staging tree before verification and from the published tree
after publication. No sidecar or game file in the source was touched.

## Verification

Before and after a copy:

```bash
set -euo pipefail
src='/Volumes/T7 Shield/PS5/GTA6'
dst='/Volumes/T7 Shield/PS5/GTA6-Organized'
# Counts and bytes in the source (expected: 260 files, 224001733126 bytes)
find "$src" -type f -print0 | xargs -0 stat -f '%z' | awk '{n++; s+=$1} END {print n, s}'

# Non-sidecar package files and directories in the destination (expected: 108 / 42)
test "$(find "$dst/Game" -type f ! -name '._*' | wc -l | tr -d ' ')" -eq 108
test "$(find "$dst/Game" -type d | wc -l | tr -d ' ')" -eq 42

# Compare the complete sorted directory-name set, not only the count.
diff -u <(cd "$src/GTA6.Xbox.v1.0.2.1-CYBERLEEK/" && find . -type d | sort) \
  <(cd "$dst/Game" && find . -type d | sort)

# Ensure the destination package root is complete.
test -f "$dst/Game/appdata0.rpf"
test -d "$dst/Game/pack"
```

For a stronger copy check, compare the copied package and the executable with exact commands. This
reads all 209 GiB and is therefore a slow, explicit verification step, not part of the copy:

```bash
set -euo pipefail
src='/Volumes/T7 Shield/PS5/GTA6'
dst='/Volumes/T7 Shield/PS5/GTA6-Organized'
changes=$(rsync -rt --no-perms --no-owner --no-group --checksum --dry-run \
  --itemize-changes --exclude='._*' \
  "$src/GTA6.Xbox.v1.0.2.1-CYBERLEEK/" "$dst/Game/")
test -z "$changes" || { printf '%s\n' "$changes"; exit 1; }
cmp "$src/game_scarlett_master.exe" "$dst/game_scarlett_master.exe"
```

If the checksum probe reports an I/O error such as `Device not configured` or `file truncated
while hashing`, verification did **not** pass. Retry it or investigate the drive; do not treat a
failed or interrupted probe as a clean result.

The copied tree can then be exercised without changing the source:

```bash
cd elvora-launcher/rust
./target/release/arcane xbox-load \
  '/Volumes/T7 Shield/PS5/GTA6-Organized/game_scarlett_master.exe' \
  --probe-unresolved --execute 150000000
```

`locate_package_root` should select `GTA6-Organized/Game` because it contains `appdata0.rpf`. A
successful run must still be judged by the same RPF/read evidence as the source run; the copy
itself proves nothing about compatibility.

## In-place alternative

Renaming or moving the original package is **not** part of this plan. It would invalidate the
known-good path used by the current runtime command and conflicts with the project rule to preserve
original game dumps. Internal names must not be changed in place. If an outer-folder rename is
still wanted, it must be an explicitly authorised, separately verified operation after a backup or
copy exists.
