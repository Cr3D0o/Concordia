# Archive codecs

`elvora-codecs` holds the byte-level readers shared by the launcher. The first codec is the
read-only Unreal Engine `.pak` reader in `src/pak.rs`.

The launcher's Swift `UnrealPak` bridge does not parse archives itself. It runs these commands from
the bundled `elvora-backend`:

```sh
elvora-backend pak-list <archive.pak>
elvora-backend pak-read <archive.pak> --path <entry>
elvora-backend pak-read <archive.pak> --suffix <suffix>
```

## `pak-list`

Prints one JSON object on stdout:

```json
{
  "version": 11,
  "mount": "../../../",
  "paths": [
    "Stray/Config/DefaultInput.ini",
    "Stray/Config/DefaultGame.ini",
    "Engine/Config/BaseInput.ini"
  ]
}
```

`version` is the pak version reported by the footer (3 to 11). `mount` is the archive's own mount
point, and `paths` are the paths after joining the mount point, in the archive index's order.

## `pak-read`

Writes the requested entry's extracted bytes to stdout with no added newline. `--path` matches the
exact path from `pak-list`; `--suffix` matches case-insensitively and picks the shortest matching
path. A stored entry is returned as stored; a zlib entry is inflated block by block.

## Errors and limits

Errors are written to stderr and the command exits 1. Usage errors exit 2. A successful `pak-list`
is always complete JSON; a failed listing never leaves a partial object on stdout.

The reader bounds every read by the file's length and these caps:

- index and directory index: 256 MiB
- one extracted entry: 1 GiB
- one compressed block: 64 MiB
- compressed blocks per entry: 65,536
- entries: 1,000,000
- one FString name: 1 MiB

Encrypted indexes, encrypted entries and compression methods other than zlib are refused. Integer
overflow, truncated archives, out-of-range offsets, invalid block ranges and corrupt zlib streams
return errors; the codec has no unchecked indexing or unbounded allocation from archive metadata.

## Supported formats

- Pak versions 3 through 11.
- The old index (versions 3 through 9).
- The encoded entries and full directory index of Unreal Engine 4.26 and later (versions 10 and 11).
- Stored entries and zlib-compressed blocks, including multiple entries and empty entries.
