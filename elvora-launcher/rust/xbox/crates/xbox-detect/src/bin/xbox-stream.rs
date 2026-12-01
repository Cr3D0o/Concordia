//! `xbox-stream <archive.rpf>`: carves an RPF9 payload, can write its stream index, and decodes
//! one mesh page (`0x4042` blobs with meshlet indices), RBF0 resource or PSIN dump.

use binary_reader::BinaryReader;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use xbox_detect::asset;
use xbox_detect::carve::{self, Carve, Stream};
use xbox_detect::decode;

const USAGE: &str = "usage: xbox-stream <archive.rpf> [--index FILE] [--limit BYTES]
                     [--first mesh|rbf0|psin] [--mesh N] [--offset HEX] [--xml FILE]
  --index FILE   write the stream index (offset, stored, inflated, kind)
  --limit N      carve only N compressed payload bytes (0 or omitted: the whole payload)
  --first KIND   decode the first graphics page, RBF0 resource or PSIN file
  --mesh N       within a graphics page, decode blob N (default 0)
  --offset HEX   decode the mesh, RBF0 or PSIN whose first stream is at this archive offset
  --xml FILE     write the decoded RBF0 tree to FILE";

const MAX_JOINED: u64 = 256 << 20;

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
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

fn print_carve(carved: &Carve) {
    println!(
        "payload {}, {} zlib streams, {} stored, {} inflated, {} unread in {} ranges",
        size(carved.payload()),
        carved.stream_count(),
        size(carved.stored),
        size(carved.inflated),
        size(carved.unread),
        carved.unread_ranges
    );
    for (kind, (streams, inflated)) in &carved.kinds() {
        println!(
            "  {:<16} {:>7} streams  {:>10}",
            kind,
            streams,
            size(*inflated)
        );
    }
}

fn describe(stream: &Stream) -> String {
    format!(
        "0x{:X}: {} stored -> {} inflated ({})",
        stream.offset,
        size(stream.stored),
        size(stream.inflated),
        stream.kind
    )
}

fn print_mesh(stream: &Stream, chunks: usize, page: &decode::PageMesh, index: usize) {
    println!(
        "stream {}{}",
        describe(stream),
        if chunks > 1 {
            format!(", joined {chunks} chunks")
        } else {
            String::new()
        }
    );
    let mesh = &page.mesh;
    println!(
        "graphics page blob {index}: {} vertices, {} meshlets, {} triangles",
        mesh.vertex_count,
        page.meshlets,
        page.triangles.len()
    );
    println!(
        "  axis {}, base ({:.3}, {:.3}, {:.3}), step ({:.6}, {:.6}, {:.6})",
        mesh.axis,
        mesh.base[0],
        mesh.base[1],
        mesh.base[2],
        mesh.step[0],
        mesh.step[1],
        mesh.step[2]
    );
    println!(
        "  bounds ({:.3}, {:.3}, {:.3}) .. ({:.3}, {:.3}, {:.3})",
        mesh.bounds.0[0],
        mesh.bounds.0[1],
        mesh.bounds.0[2],
        mesh.bounds.1[0],
        mesh.bounds.1[1],
        mesh.bounds.1[2]
    );
    let sample: Vec<String> = mesh
        .positions
        .iter()
        .take(6)
        .map(|p| format!("({:.3}, {:.3}, {:.3})", p[0], p[1], p[2]))
        .collect();
    println!("  first positions: {}", sample.join(", "));
    let triangles: Vec<String> = page
        .triangles
        .iter()
        .take(6)
        .map(|t| format!("{} {} {}", t[0], t[1], t[2]))
        .collect();
    println!("  first triangles: {}", triangles.join(" | "));
}

fn print_rbf0(stream: &Stream, tree: &decode::Rbf0, chunks: usize, xml: Option<&Path>) {
    println!(
        "stream {}{}",
        describe(stream),
        if chunks > 1 {
            format!(", joined {chunks} chunks")
        } else {
            String::new()
        }
    );
    println!(
        "rbf0: {} layout, {} elements, {} attributes, {} values, {} texts, {} descriptors, root \"{}\"",
        if tree.wide { "wide (8-byte)" } else { "narrow (4-byte)" },
        tree.elements,
        tree.attributes,
        tree.values,
        tree.texts,
        tree.descriptors,
        tree.root.name
    );
    if let Some(path) = xml {
        match std::fs::write(path, tree.xml()) {
            Ok(()) => println!("  XML written to {}", path.display()),
            Err(error) => println!("  XML error: {error}"),
        }
        return;
    }
    let text = tree.xml();
    for line in text.lines().take(40) {
        println!("  {line}");
    }
    if text.lines().count() > 40 {
        println!(
            "  ... ({} lines; use --xml FILE for all)",
            text.lines().count()
        );
    }
}

fn main() -> ExitCode {
    let mut archive: Option<PathBuf> = None;
    let mut index: Option<PathBuf> = None;
    let mut xml: Option<PathBuf> = None;
    let mut limit = 0;
    let mut first: Option<String> = None;
    let mut mesh_index = 0usize;
    let mut offset: Option<u64> = None;
    let mut arguments = std::env::args_os().skip(1);
    while let Some(argument) = arguments.next() {
        if argument == "--index" {
            match arguments.next() {
                Some(path) => index = Some(PathBuf::from(path)),
                None => return usage(),
            }
        } else if argument == "--xml" {
            match arguments.next() {
                Some(path) => xml = Some(PathBuf::from(path)),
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
        } else if argument == "--mesh" {
            match arguments
                .next()
                .and_then(|value| value.to_string_lossy().parse().ok())
            {
                Some(value) => mesh_index = value,
                None => return usage(),
            }
        } else if argument == "--offset" {
            match arguments
                .next()
                .and_then(|value| parse_bytes(&value.to_string_lossy()))
            {
                Some(value) => offset = Some(value),
                None => return usage(),
            }
        } else if argument == "--first" {
            match arguments.next() {
                Some(kind) => first = Some(kind.to_string_lossy().into_owned()),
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
    let Some(archive) = archive else {
        return usage();
    };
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
    println!("{}", archive.display());
    print_carve(&carved);
    if let Some(path) = &index {
        let text = format!(
            "# archive {}\n# payload 0x{:X}..0x{:X}\n# carved {} of {} bytes\n{}",
            archive.display(),
            carved.start,
            carved.end,
            carved.scanned,
            carved.payload(),
            carved.index_tsv()
        );
        match std::fs::write(path, text) {
            Ok(()) => println!("index written to {}", path.display()),
            Err(error) => println!("index error: {error}"),
        }
    }
    let streams = &carved.streams;
    let wanted = if let Some(kind) = first.as_deref() {
        match kind {
            "mesh" | "graphics" => "mesh blob",
            "rbf0" => "RBF0",
            "psin" => "PSIN",
            _ => {
                eprintln!("unknown stream kind {kind}; use mesh, rbf0 or psin");
                return ExitCode::from(2);
            }
        }
    } else if let Some(offset) = offset {
        match streams.iter().find(|stream| stream.offset == offset) {
            Some(stream) if stream.kind == "mesh blob" => "mesh blob",
            Some(stream) if stream.kind == "RBF0" => "RBF0",
            Some(stream) if stream.kind == "PSIN" => "PSIN",
            Some(stream) => {
                eprintln!(
                    "stream 0x{offset:X} is {}; use mesh, rbf0 or psin",
                    stream.kind
                );
                return ExitCode::from(2);
            }
            None => {
                eprintln!("no stream starts at 0x{offset:X}");
                return ExitCode::from(2);
            }
        }
    } else {
        return ExitCode::SUCCESS;
    };
    let mut reader = match BinaryReader::open(&archive) {
        Ok(reader) => reader,
        Err(error) => {
            eprintln!("{}: {error}", archive.display());
            return ExitCode::FAILURE;
        }
    };
    let mut decoded = false;
    for head in 0..streams.len() {
        if streams[head].kind != wanted {
            continue;
        }
        if offset.is_some_and(|offset| streams[head].offset != offset) {
            continue;
        }
        if wanted == "RBF0" {
            // Join continuation chunks only while the record stream is still truncated.
            let mut joined = Vec::new();
            let mut last = head;
            let mut chunk = head;
            while chunk <= last {
                if chunk > head && !carve::continues(streams, chunk - 1) {
                    break;
                }
                let bytes = match carve::inflate_stream(&mut reader, &streams[chunk], 64 << 20) {
                    Ok(Some(bytes)) => bytes,
                    Ok(None) => break,
                    Err(error) => {
                        eprintln!("stream 0x{:X}: {error}", streams[chunk].offset);
                        chunk += 1;
                        continue;
                    }
                };
                joined.extend_from_slice(&bytes);
                match decode::rbf0(&joined) {
                    Ok(tree) => {
                        print_rbf0(&streams[head], &tree, chunk - head + 1, xml.as_deref());
                        decoded = true;
                        break;
                    }
                    Err(decode::RbfError::Truncated) => {
                        if carve::continues(streams, last) {
                            last += 1;
                        }
                    }
                    Err(error) => {
                        eprintln!("stream 0x{:X}: {error}", streams[head].offset);
                        break;
                    }
                }
                if joined.len() as u64 >= MAX_JOINED {
                    break;
                }
                chunk += 1;
            }
        } else if wanted == "PSIN" {
            let mut joined = Vec::new();
            let mut chunk = head;
            loop {
                match carve::inflate_stream(&mut reader, &streams[chunk], MAX_JOINED) {
                    Ok(Some(bytes)) => joined.extend_from_slice(&bytes),
                    Ok(None) => break,
                    Err(error) => {
                        eprintln!("stream 0x{:X}: {error}", streams[chunk].offset);
                        break;
                    }
                }
                if let Some(psin) = asset::psin(&joined) {
                    if psin.is_complete(joined.len()) {
                        println!(
                            "\nPSIN 0x{:X}  {} chunks  {} bytes",
                            streams[head].offset,
                            chunk - head + 1,
                            joined.len()
                        );
                        print!("{}", psin.text());
                        decoded = true;
                        break;
                    }
                }
                if !carve::continues(streams, chunk) {
                    eprintln!(
                        "PSIN 0x{:X}: section chain still incomplete after {} bytes",
                        streams[head].offset,
                        joined.len()
                    );
                    break;
                }
                chunk += 1;
                if joined.len() as u64 >= MAX_JOINED {
                    break;
                }
            }
        } else {
            // A graphics page is one run through its 16-byte-aligned continuation chunks; parse once
            // the whole run is joined, because the first chunk can end after a complete blob.
            let mut last = head;
            while last + 1 < streams.len() && carve::continues(streams, last) {
                last += 1;
            }
            let mut joined = Vec::new();
            let mut chunks = 0;
            for chunk in head..=last {
                if chunk > head && !carve::continues(streams, chunk - 1) {
                    break;
                }
                match carve::inflate_stream(&mut reader, &streams[chunk], MAX_JOINED) {
                    Ok(Some(bytes)) => {
                        joined.extend_from_slice(&bytes);
                        chunks += 1;
                    }
                    Ok(None) => break,
                    Err(error) => {
                        eprintln!("stream 0x{:X}: {error}", streams[chunk].offset);
                        break;
                    }
                }
                if joined.len() as u64 >= MAX_JOINED {
                    break;
                }
            }
            let pages = decode::graphics_page(&joined);
            if let Some(page) = pages.get(mesh_index).or_else(|| pages.first()) {
                print_mesh(
                    &streams[head],
                    chunks,
                    page,
                    mesh_index.min(pages.len() - 1),
                );
                decoded = true;
            }
        }
        if decoded {
            break;
        }
    }
    if !decoded {
        eprintln!("no decodable {wanted} stream found");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}
