//! `xbox-extract <archive.rpf> --out DIR`: decodes the carved resources of one RPF9 archive
//! into files. Graphics pages become OBJ meshes named from the drawable's recovered
//! `name.#dr` string, `RBF0` resources become XML, `PSIN` files become section/schema dumps,
//! PRD0 type 0x7A meta resources become structural dumps and XML/text resources are reassembled
//! from their 64 KiB parts. Everything written is recorded in `manifest.tsv`.

use binary_reader::BinaryReader;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::process::ExitCode;
use xbox_detect::asset;
use xbox_detect::carve::{self, Stream};
use xbox_detect::decode;

const USAGE: &str = "usage: xbox-extract <archive.rpf> --out DIR [--limit BYTES]
                     [--max-bytes N] [--only mesh,rbf0,psi,meta,xml,raw]
  --out DIR        directory to write decoded files and manifest.tsv
  --limit N        carve only N compressed payload bytes (0 or omitted: the whole payload)
  --max-bytes N    stop after writing roughly N decoded bytes
  --only KINDS     comma-separated subset of mesh, rbf0, psi, meta, xml, raw
                   (default: all but raw)";

/// A single resource is never inflated past this; the largest real page is a few MiB.
const MAX_RESOURCE: u64 = 256 << 20;

fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn parse_bytes(text: &str) -> Option<u64> {
    let text = text.trim();
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16).ok();
    }
    let (number, multiplier) = [("KiB", 1u64 << 10), ("MiB", 1 << 20), ("GiB", 1 << 30)]
        .iter()
        .find_map(|(suffix, multiplier)| {
            text.strip_suffix(suffix)
                .map(|number| (number, *multiplier))
        })
        .unwrap_or((text, 1));
    number.trim().parse::<u64>().ok()?.checked_mul(multiplier)
}

fn sanitize(name: &str) -> String {
    let mut out = String::new();
    for character in name.chars() {
        if character.is_ascii_alphanumeric() || character == '_' || character == '-' {
            out.push(character.to_ascii_lowercase());
        } else {
            out.push('_');
        }
        if out.len() >= 96 {
            break;
        }
    }
    out.trim_matches('_').to_string()
}

#[derive(Default)]
struct Options {
    mesh: bool,
    rbf0: bool,
    psi: bool,
    meta: bool,
    xml: bool,
    raw: bool,
}

impl Options {
    fn all() -> Self {
        Options {
            mesh: true,
            rbf0: true,
            psi: true,
            meta: true,
            xml: true,
            raw: false,
        }
    }

    fn select(&mut self, kinds: &str) -> bool {
        let mut any = false;
        for kind in kinds.split(',').map(str::trim) {
            match kind {
                "mesh" | "meshes" => self.mesh = true,
                "rbf0" => self.rbf0 = true,
                "psi" | "psin" => self.psi = true,
                "meta" => self.meta = true,
                "xml" => self.xml = true,
                "raw" => self.raw = true,
                "all" => *self = Options::all(),
                _ => return false,
            }
            any = true;
        }
        any
    }
}

struct Output {
    root: PathBuf,
    manifest: String,
    files: u64,
    bytes: u64,
    blank: u64,
    stopped: bool,
    max_bytes: u64,
    used: HashMap<String, u32>,
    by_kind: BTreeMap<&'static str, (u64, u64)>,
    named: usize,
}

impl Output {
    fn new(root: PathBuf, max_bytes: u64) -> Self {
        Output {
            root,
            manifest: String::from("# file\tkind\tname\toffset\tstored\tinflated\tchunks\n"),
            files: 0,
            bytes: 0,
            blank: 0,
            stopped: false,
            max_bytes,
            used: HashMap::new(),
            by_kind: BTreeMap::new(),
            named: 0,
        }
    }

    fn room(&self, length: u64) -> bool {
        self.max_bytes == 0 || self.bytes + length <= self.max_bytes
    }

    fn stem(&mut self, name: Option<&str>, offset: u64) -> String {
        let base = name.map(sanitize).unwrap_or_default();
        if base.is_empty() {
            return format!("{offset:08x}");
        }
        let seen = self.used.entry(base.clone()).or_insert(0);
        *seen += 1;
        if *seen == 1 {
            base
        } else {
            format!("{base}-{offset:08x}")
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn write(
        &mut self,
        directory: &str,
        stem: &str,
        extension: &str,
        kind: &'static str,
        name: Option<&str>,
        offset: u64,
        stored: u64,
        inflated: u64,
        chunks: usize,
        bytes: &[u8],
    ) -> std::io::Result<()> {
        let directory = self.root.join(directory);
        std::fs::create_dir_all(&directory)?;
        let path = directory.join(format!("{stem}.{extension}"));
        std::fs::write(&path, bytes)?;
        let relative = path
            .strip_prefix(&self.root)
            .unwrap_or(&path)
            .display()
            .to_string();
        self.files += 1;
        self.bytes += bytes.len() as u64;
        if name.is_some() {
            self.named += 1;
        }
        let entry = self.by_kind.entry(kind).or_default();
        entry.0 += 1;
        entry.1 += bytes.len() as u64;
        self.manifest.push_str(&format!(
            "{relative}\t{kind}\t{}\t0x{:X}\t{}\t{}\t{chunks}\n",
            name.unwrap_or("-"),
            offset,
            stored,
            inflated
        ));
        Ok(())
    }
}

fn inflate(
    reader: &mut BinaryReader<std::fs::File>,
    stream: &Stream,
) -> Result<Option<Vec<u8>>, String> {
    carve::inflate_stream(reader, stream, MAX_RESOURCE).map_err(|error| error.to_string())
}

/// Inflates `head`, then appends 16-byte-aligned continuation chunks while `stop` says so.
fn joined(
    reader: &mut BinaryReader<std::fs::File>,
    streams: &[Stream],
    head: usize,
    mut merge: impl FnMut(&[u8]) -> bool,
) -> Result<(Vec<u8>, usize), String> {
    let mut bytes = match inflate(reader, &streams[head])? {
        Some(bytes) => bytes,
        None => return Ok((Vec::new(), 1)),
    };
    let mut chunk = head;
    while merge(&bytes) && carve::continues(streams, chunk) {
        let next = chunk + 1;
        match inflate(reader, &streams[next])? {
            Some(more) => bytes.extend_from_slice(&more),
            None => break,
        }
        chunk = next;
        if bytes.len() as u64 >= MAX_RESOURCE {
            break;
        }
    }
    Ok((bytes, chunk - head + 1))
}

/// Total compressed and inflated bytes across the streams a resource occupies. A resource stored
/// in several parts must report all of them, not only the first part.
fn span(streams: &[Stream], first: usize, chunks: usize) -> (u64, u64) {
    streams[first..first + chunks]
        .iter()
        .fold((0, 0), |(stored, inflated), stream| {
            (stored + stream.stored, inflated + stream.inflated)
        })
}

/// A stream that begins an XML document (with or without a UTF-8 byte order mark).
fn xml_start(bytes: &[u8]) -> bool {
    bytes
        .strip_prefix(&[0xEF, 0xBB, 0xBF])
        .unwrap_or(bytes)
        .starts_with(b"<?xml")
}

fn main() -> ExitCode {
    let mut archive: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut limit = 0u64;
    let mut max_bytes = 0u64;
    let mut options = Options::all();
    let mut only: Option<String> = None;
    let mut arguments = std::env::args_os().skip(1);
    while let Some(argument) = arguments.next() {
        if argument == "--out" {
            match arguments.next() {
                Some(path) => out = Some(PathBuf::from(path)),
                None => return usage(),
            }
        } else if argument == "--limit" {
            match arguments
                .next()
                .and_then(|value| parse_bytes(&value.to_string_lossy()))
            {
                Some(bytes) => limit = bytes,
                None => return usage(),
            }
        } else if argument == "--max-bytes" {
            match arguments
                .next()
                .and_then(|value| parse_bytes(&value.to_string_lossy()))
            {
                Some(bytes) => max_bytes = bytes,
                None => return usage(),
            }
        } else if argument == "--only" {
            match arguments.next() {
                Some(kinds) => only = Some(kinds.to_string_lossy().into_owned()),
                None => return usage(),
            }
        } else if argument == "--help" || argument == "-h" {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        } else if archive.is_none() {
            archive = Some(PathBuf::from(argument));
        } else {
            return usage();
        }
    }
    let (Some(archive), Some(out)) = (archive, out) else {
        return usage();
    };
    if let Some(kinds) = &only {
        options = Options::default();
        if !options.select(kinds) {
            eprintln!("unknown kind list {kinds}");
            return usage();
        }
    }
    let carved = match carve::carve_path(&archive, limit) {
        Ok(Some(carved)) => carved,
        Ok(None) => {
            eprintln!("{}: not an RPF9 archive", archive.display());
            return ExitCode::FAILURE;
        }
        Err(error) => {
            eprintln!("{}: {error}", archive.display());
            return ExitCode::FAILURE;
        }
    };
    println!(
        "{}: {} streams, {} inflated, {} unread",
        archive.display(),
        carved.stream_count(),
        size(carved.inflated),
        size(carved.unread)
    );
    if let Err(error) = std::fs::create_dir_all(&out) {
        eprintln!("{}: {error}", out.display());
        return ExitCode::FAILURE;
    }
    let mut reader = match BinaryReader::open(&archive) {
        Ok(reader) => reader,
        Err(error) => {
            eprintln!("{}: {error}", archive.display());
            return ExitCode::FAILURE;
        }
    };
    let mut output = Output::new(out.clone(), max_bytes);
    let streams = &carved.streams;
    let mut pending: Option<String> = None;
    let mut index = 0;
    while index < streams.len() {
        let stream = &streams[index];
        let mut chunks = 1;
        let bytes = if stream.kind == "mesh blob" && options.mesh {
            let (bytes, joined) = match joined(&mut reader, streams, index, |_| true) {
                Ok(result) => result,
                Err(error) => {
                    eprintln!("stream 0x{:X}: {error}", stream.offset);
                    index += 1;
                    continue;
                }
            };
            chunks = joined;
            bytes
        } else if stream.kind == "RBF0" && options.rbf0 {
            let (bytes, joined) = match joined(&mut reader, streams, index, |bytes| {
                decode::rbf0(bytes) == Err(decode::RbfError::Truncated)
            }) {
                Ok(result) => result,
                Err(error) => {
                    eprintln!("stream 0x{:X}: {error}", stream.offset);
                    index += 1;
                    continue;
                }
            };
            chunks = joined;
            bytes
        } else if stream.kind == "PSIN" && options.psi {
            let (bytes, joined) = match joined(&mut reader, streams, index, |bytes| {
                !asset::psin(bytes).is_some_and(|psin| psin.is_complete(bytes.len()))
            }) {
                Ok(result) => result,
                Err(error) => {
                    eprintln!("stream 0x{:X}: {error}", stream.offset);
                    index += 1;
                    continue;
                }
            };
            chunks = joined;
            bytes
        } else if stream.kind == "XML" && options.xml {
            // XML and text resources are stored as 64 KiB parts; a part that is not exactly
            // 64 KiB ends the document. A following document starts with its own declaration.
            let mut bytes = match inflate(&mut reader, stream) {
                Ok(Some(bytes)) => bytes,
                Ok(None) => Vec::new(),
                Err(error) => {
                    eprintln!("stream 0x{:X}: {error}", stream.offset);
                    index += 1;
                    continue;
                }
            };
            while bytes.len() % (64 << 10) == 0 && carve::continues(streams, index + chunks - 1) {
                let next = index + chunks;
                let more = match inflate(&mut reader, &streams[next]) {
                    Ok(Some(more)) => more,
                    Ok(None) => break,
                    Err(error) => {
                        eprintln!("stream 0x{:X}: {error}", streams[next].offset);
                        break;
                    }
                };
                if xml_start(&more) {
                    break;
                }
                bytes.extend_from_slice(&more);
                chunks += 1;
                if bytes.len() as u64 >= MAX_RESOURCE {
                    break;
                }
            }
            bytes
        } else {
            match inflate(&mut reader, stream) {
                Ok(Some(bytes)) => bytes,
                Ok(None) => Vec::new(),
                Err(error) => {
                    eprintln!("stream 0x{:X}: {error}", stream.offset);
                    index += 1;
                    continue;
                }
            }
        };
        let (stored, inflated) = span(streams, index, chunks);
        index += chunks;
        if bytes.is_empty() || bytes.iter().all(|byte| *byte == 0) {
            output.blank += 1;
            continue;
        }

        let names = if asset::is_system_page(&bytes) {
            asset::names(&bytes)
        } else {
            Vec::new()
        };
        let name = pending.take();
        let mut handled = false;
        if stream.kind == "mesh blob" && options.mesh {
            let pages = decode::graphics_page(&bytes);
            if !pages.is_empty() {
                let text = asset::obj(&pages);
                let stem = output.stem(name.as_deref(), stream.offset);
                if !output.room(text.len() as u64) {
                    output.stopped = true;
                    break;
                }
                if let Err(error) = output.write(
                    "meshes",
                    &stem,
                    "obj",
                    "mesh",
                    name.as_deref(),
                    stream.offset,
                    stored,
                    inflated,
                    chunks,
                    text.as_bytes(),
                ) {
                    eprintln!("{}: {error}", archive.display());
                    return ExitCode::FAILURE;
                }
                handled = true;
            }
        } else if stream.kind == "page directory" && options.meta {
            if let Some(meta) = asset::meta(&bytes) {
                let text = meta.text();
                if !output.room(text.len() as u64) {
                    output.stopped = true;
                    break;
                }
                let stem = format!("{:08x}", stream.offset);
                if let Err(error) = output.write(
                    "meta",
                    &stem,
                    "meta.txt",
                    "meta",
                    None,
                    stream.offset,
                    stored,
                    inflated,
                    chunks,
                    text.as_bytes(),
                ) {
                    eprintln!("{}: {error}", archive.display());
                    return ExitCode::FAILURE;
                }
                handled = true;
            }
        } else if stream.kind == "PSIN" && options.psi {
            if let Some(psin) = asset::psin(&bytes).filter(|psin| psin.is_complete(bytes.len())) {
                let text = psin.text();
                if !output.room(text.len() as u64) {
                    output.stopped = true;
                    break;
                }
                let stem = format!("{:08x}", stream.offset);
                if let Err(error) = output.write(
                    "psi",
                    &stem,
                    "psin.txt",
                    "psi",
                    None,
                    stream.offset,
                    stored,
                    inflated,
                    chunks,
                    text.as_bytes(),
                ) {
                    eprintln!("{}: {error}", archive.display());
                    return ExitCode::FAILURE;
                }
                handled = true;
            }
        } else if xml_start(&bytes) && options.xml {
            let stem = format!("{:08x}", stream.offset);
            if !output.room(bytes.len() as u64) {
                output.stopped = true;
                break;
            }
            if let Err(error) = output.write(
                "xml",
                &stem,
                "xml",
                "xml",
                None,
                stream.offset,
                stored,
                inflated,
                chunks,
                &bytes,
            ) {
                eprintln!("{}: {error}", archive.display());
                return ExitCode::FAILURE;
            }
            handled = true;
        } else if stream.kind == "RBF0" && options.rbf0 {
            if let Ok(tree) = decode::rbf0(&bytes) {
                let text = tree.xml();
                if !output.room(text.len() as u64) {
                    output.stopped = true;
                    break;
                }
                let stem = format!("{:08x}", stream.offset);
                if let Err(error) = output.write(
                    "rbf0",
                    &stem,
                    "xml",
                    "rbf0",
                    None,
                    stream.offset,
                    stored,
                    inflated,
                    chunks,
                    text.as_bytes(),
                ) {
                    eprintln!("{}: {error}", archive.display());
                    return ExitCode::FAILURE;
                }
                handled = true;
            }
        }
        if !handled && options.raw && output.room(bytes.len() as u64) {
            let stem = output.stem(names.first().map(String::as_str), stream.offset);
            if let Err(error) = output.write(
                "raw",
                &stem,
                "bin",
                "raw",
                None,
                stream.offset,
                stored,
                inflated,
                chunks,
                &bytes,
            ) {
                eprintln!("{}: {error}", archive.display());
                return ExitCode::FAILURE;
            }
        }
        if let Some(first) = names.first() {
            pending = Some(first.clone());
        }
    }

    let manifest = out.join("manifest.tsv");
    if let Err(error) = std::fs::write(&manifest, &output.manifest) {
        eprintln!("{}: {error}", manifest.display());
        return ExitCode::FAILURE;
    }
    println!(
        "wrote {} files, {} decoded{}",
        output.files,
        size(output.bytes),
        if output.stopped {
            " (stopped at --max-bytes)"
        } else {
            ""
        }
    );
    println!("  {:<6} {:>7} files  {:>10}", "kind", "", "bytes");
    for (kind, (files, bytes)) in &output.by_kind {
        println!("  {kind:<6} {files:>7} files  {:>10}", size(*bytes));
    }
    println!(
        "  {} meshes carry a recovered asset name, {} blank streams skipped",
        output.named, output.blank
    );
    println!("manifest written to {}", manifest.display());
    ExitCode::SUCCESS
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}
