//! `xbox-render <archive.rpf>`: finds the largest graphics page in an RPF9 archive, joins its
//! zlib chunks, and renders its positions and meshlet triangles to a PNG with a z-buffer.
//!
//! Only one page is held at a time and only the best page is kept, so peak memory is the carver's
//! index plus one page and the framebuffer, not the archive or the inflated payload.

use binary_reader::BinaryReader;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use xbox_detect::carve;
use xbox_detect::decode;

const USAGE: &str = "usage: xbox-render <archive.rpf> [--out FILE] [--mesh N] [--list]
                     [--width N] [--height N] [--yaw DEG] [--pitch DEG] [--limit BYTES]
  --out FILE     PNG path (default mesh.png)
  --mesh N       render the Nth page with triangles (default: the largest)
  --list         list candidate pages and exit
  --width N      output width (default 1100)
  --height N     output height (default 1100)
  --yaw DEG      rotate the model around its vertical axis (default 39)
  --pitch DEG    tilt the camera (default 26)
  --limit N      carve only N compressed payload bytes (0 or omitted: all)";

const MAX_PAGE: u64 = 192 << 20;
const SUPERSAMPLE: usize = 2;

fn parse_bytes(text: &str) -> Option<u64> {
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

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

struct Candidate {
    page: decode::PageMesh,
    stream: u64,
    blob: usize,
    chunks: usize,
}

impl Candidate {
    fn describe(&self, index: usize) -> String {
        format!(
            "page {index}: stream 0x{:X}, blob {}, {} vertices, {} triangles, {} meshlets{}",
            self.stream,
            self.blob,
            self.page.mesh.vertex_count,
            self.page.triangles.len(),
            self.page.meshlets,
            if self.chunks > 1 {
                format!(", {} chunks", self.chunks)
            } else {
                String::new()
            }
        )
    }
}

fn find_page(
    carved: &carve::Carve,
    reader: &mut BinaryReader<std::fs::File>,
    wanted: Option<usize>,
) -> Option<Candidate> {
    let mut seen = 0;
    let mut best: Option<Candidate> = None;
    let mut best_triangles = 0;
    let streams = &carved.streams;
    let mut consumed = vec![false; streams.len()];
    for head in 0..streams.len() {
        if consumed[head] || streams[head].kind != "mesh blob" {
            continue;
        }
        // A graphics page continues through 16-byte-aligned chunks that are not a resource head.
        let mut last = head;
        while last + 1 < streams.len() && !consumed[last + 1] && carve::continues(streams, last) {
            last += 1;
        }
        let mut joined = Vec::new();
        let mut chunks = 0usize;
        for chunk in head..=last {
            if chunk > head && (consumed[chunk] || !carve::continues(streams, chunk - 1)) {
                break;
            }
            match carve::inflate_stream(reader, &streams[chunk], MAX_PAGE) {
                Ok(Some(bytes)) => {
                    joined.extend_from_slice(&bytes);
                    chunks += 1;
                    if chunk > head {
                        consumed[chunk] = true;
                    }
                }
                Ok(None) => {
                    eprintln!(
                        "skip resource 0x{:X}: a chunk exceeds {}",
                        streams[head].offset,
                        size(MAX_PAGE)
                    );
                    break;
                }
                Err(error) => {
                    eprintln!("skip stream 0x{:X}: {error}", streams[chunk].offset);
                    break;
                }
            }
            if joined.len() as u64 >= MAX_PAGE {
                break;
            }
        }
        let pages = decode::graphics_page(&joined);
        if pages.is_empty() {
            continue;
        }
        for (blob, page) in pages.into_iter().enumerate() {
            let triangles = page.triangles.len();
            let candidate = Candidate {
                page,
                stream: streams[head].offset,
                blob,
                chunks,
            };
            println!("{}", candidate.describe(seen));
            if let Some(want) = wanted {
                if seen == want {
                    return Some(candidate);
                }
            } else if triangles > best_triangles {
                best_triangles = triangles;
                best = Some(candidate);
            }
            seen += 1;
        }
    }
    best
}

fn normalize(vector: [f32; 3]) -> Option<[f32; 3]> {
    let length = (vector[0] * vector[0] + vector[1] * vector[1] + vector[2] * vector[2]).sqrt();
    if length <= 1e-12 || !length.is_finite() {
        return None;
    }
    Some([vector[0] / length, vector[1] / length, vector[2] / length])
}

struct Canvas {
    width: usize,
    height: usize,
    rgb: Vec<u8>,
    depth: Vec<f32>,
}

fn edge(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

impl Canvas {
    fn new(width: usize, height: usize) -> Self {
        let mut rgb = vec![0u8; width * height * 3];
        for y in 0..height {
            let t = y as f32 / (height - 1).max(1) as f32;
            let top = [15.0, 17.0, 23.0];
            let bottom = [34.0, 38.0, 48.0];
            for x in 0..width {
                let at = (y * width + x) * 3;
                for channel in 0..3 {
                    rgb[at + channel] = (top[channel] + (bottom[channel] - top[channel]) * t) as u8;
                }
            }
        }
        Canvas {
            width,
            height,
            rgb,
            depth: vec![f32::INFINITY; width * height],
        }
    }

    fn triangle(
        &mut self,
        a: ([f32; 2], f32),
        b: ([f32; 2], f32),
        c: ([f32; 2], f32),
        color: [u8; 3],
    ) {
        let (a, za) = a;
        let (b, zb) = b;
        let (c, zc) = c;
        let mut area = edge(a, b, c);
        if !area.is_finite() || area.abs() < 1e-9 {
            return;
        }
        let (mut b, mut zb, mut c, mut zc) = (b, zb, c, zc);
        if area < 0.0 {
            std::mem::swap(&mut b, &mut c);
            std::mem::swap(&mut zb, &mut zc);
            area = -area;
        }
        let min_x = a[0].min(b[0]).min(c[0]).floor().max(0.0) as usize;
        let max_x = (a[0].max(b[0]).max(c[0]).ceil() as isize)
            .min(self.width as isize - 1)
            .max(0) as usize;
        let min_y = a[1].min(b[1]).min(c[1]).floor().max(0.0) as usize;
        let max_y = (a[1].max(b[1]).max(c[1]).ceil() as isize)
            .min(self.height as isize - 1)
            .max(0) as usize;
        if min_x > max_x || min_y > max_y {
            return;
        }
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let p = [x as f32 + 0.5, y as f32 + 0.5];
                let w0 = edge(b, c, p) / area;
                let w1 = edge(c, a, p) / area;
                let w2 = edge(a, b, p) / area;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = w0 * za + w1 * zb + w2 * zc;
                if !z.is_finite() {
                    continue;
                }
                let index = y * self.width + x;
                if z >= self.depth[index] {
                    continue;
                }
                self.depth[index] = z;
                let at = index * 3;
                self.rgb[at] = color[0];
                self.rgb[at + 1] = color[1];
                self.rgb[at + 2] = color[2];
            }
        }
    }

    fn downsample(&self) -> (usize, usize, Vec<u8>) {
        let width = self.width / SUPERSAMPLE;
        let height = self.height / SUPERSAMPLE;
        let mut out = vec![0u8; width * height * 3];
        for y in 0..height {
            for x in 0..width {
                let mut sum = [0u32; 3];
                for dy in 0..SUPERSAMPLE {
                    for dx in 0..SUPERSAMPLE {
                        let at = ((y * SUPERSAMPLE + dy) * self.width + x * SUPERSAMPLE + dx) * 3;
                        for channel in 0..3 {
                            sum[channel] += self.rgb[at + channel] as u32;
                        }
                    }
                }
                let samples = (SUPERSAMPLE * SUPERSAMPLE) as u32;
                let at = (y * width + x) * 3;
                for channel in 0..3 {
                    out[at + channel] = (sum[channel] / samples) as u8;
                }
            }
        }
        (width, height, out)
    }
}

fn render(
    page: &decode::PageMesh,
    width: usize,
    height: usize,
    yaw_degrees: f32,
    pitch_degrees: f32,
) -> Canvas {
    let mesh = &page.mesh;
    let mut center = [0.0f32; 3];
    for axis in 0..3 {
        center[axis] = (mesh.bounds.0[axis] + mesh.bounds.1[axis]) * 0.5;
    }
    let canvas_width = width * SUPERSAMPLE;
    let canvas_height = height * SUPERSAMPLE;
    let yaw = yaw_degrees.to_radians();
    let pitch = pitch_degrees.to_radians();
    let (sin_yaw, cos_yaw) = yaw.sin_cos();
    let (sin_pitch, cos_pitch) = pitch.sin_cos();
    let light = normalize([-0.45, -0.6, 0.68]).unwrap_or([0.0, 0.0, 1.0]);

    // Rotate first, then fit the projected extents so a long, thin object fills the frame.
    let mut rotated = Vec::with_capacity(mesh.positions.len());
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_z = f32::INFINITY;
    let mut max_z = f32::NEG_INFINITY;
    for position in &mesh.positions {
        let x = position[0] - center[0];
        let y = position[1] - center[1];
        let z = position[2] - center[2];
        let x1 = cos_yaw * x - sin_yaw * y;
        let y1 = sin_yaw * x + cos_yaw * y;
        let y2 = cos_pitch * y1 - sin_pitch * z;
        let z2 = sin_pitch * y1 + cos_pitch * z;
        min_x = min_x.min(x1);
        max_x = max_x.max(x1);
        min_z = min_z.min(z2);
        max_z = max_z.max(z2);
        rotated.push([x1, y2, z2]);
    }
    let span_x = (max_x - min_x).max(1e-6);
    let span_z = (max_z - min_z).max(1e-6);
    let scale = (canvas_width as f32 * 0.86 / span_x).min(canvas_height as f32 * 0.86 / span_z);
    let offset_x = (min_x + max_x) * 0.5;
    let offset_z = (min_z + max_z) * 0.5;
    let mut projected = Vec::with_capacity(mesh.positions.len());
    for point in &rotated {
        let screen = [
            canvas_width as f32 * 0.5 + (point[0] - offset_x) * scale,
            canvas_height as f32 * 0.5 - (point[2] - offset_z) * scale,
        ];
        projected.push((screen, point[1]));
    }

    let mut canvas = Canvas::new(canvas_width, canvas_height);
    for triangle in &page.triangles {
        let a = triangle[0] as usize;
        let b = triangle[1] as usize;
        let c = triangle[2] as usize;
        let (Some(&pa), Some(&pb), Some(&pc)) =
            (projected.get(a), projected.get(b), projected.get(c))
        else {
            continue;
        };
        let ra = rotated[a];
        let rb = rotated[b];
        let rc = rotated[c];
        let edge1 = [rb[0] - ra[0], rb[1] - ra[1], rb[2] - ra[2]];
        let edge2 = [rc[0] - ra[0], rc[1] - ra[1], rc[2] - ra[2]];
        let normal = [
            edge1[1] * edge2[2] - edge1[2] * edge2[1],
            edge1[2] * edge2[0] - edge1[0] * edge2[2],
            edge1[0] * edge2[1] - edge1[1] * edge2[0],
        ];
        let Some(normal) = normalize(normal) else {
            continue;
        };
        let lambert = (normal[0] * light[0] + normal[1] * light[1] + normal[2] * light[2])
            .abs()
            .powf(0.85);
        let intensity = 0.20 + 0.80 * lambert;
        let color = [
            (18.0 + 198.0 * intensity).min(255.0) as u8,
            (21.0 + 188.0 * intensity).min(255.0) as u8,
            (26.0 + 170.0 * intensity).min(255.0) as u8,
        ];
        canvas.triangle(pa, pb, pc, color);
    }
    canvas
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn chunk(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn write_png(path: &Path, width: usize, height: usize, rgb: &[u8]) -> std::io::Result<()> {
    let mut raw = Vec::with_capacity(height * (1 + width * 3));
    for row in rgb.chunks(width * 3) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw)?;
    let compressed = encoder.finish()?;
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&(width as u32).to_be_bytes());
    header.extend_from_slice(&(height as u32).to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &header);
    chunk(&mut png, b"IDAT", &compressed);
    chunk(&mut png, b"IEND", &[]);
    std::fs::write(path, png)
}

fn main() -> ExitCode {
    let mut archive: Option<PathBuf> = None;
    let mut out = PathBuf::from("mesh.png");
    let mut wanted: Option<usize> = None;
    let mut list = false;
    let mut width = 1100usize;
    let mut height = 1100usize;
    let mut yaw = 39.0f32;
    let mut pitch = 26.0f32;
    let mut limit = 0u64;
    let mut arguments = std::env::args_os().skip(1);
    while let Some(argument) = arguments.next() {
        if argument == "--out" {
            match arguments.next() {
                Some(path) => out = PathBuf::from(path),
                None => return usage(),
            }
        } else if argument == "--mesh" {
            match arguments
                .next()
                .and_then(|value| value.to_string_lossy().parse().ok())
            {
                Some(value) => wanted = Some(value),
                None => return usage(),
            }
        } else if argument == "--list" {
            list = true;
        } else if argument == "--width" {
            match arguments
                .next()
                .and_then(|value| value.to_string_lossy().parse::<usize>().ok())
            {
                Some(value) => width = value.max(64),
                None => return usage(),
            }
        } else if argument == "--height" {
            match arguments
                .next()
                .and_then(|value| value.to_string_lossy().parse::<usize>().ok())
            {
                Some(value) => height = value.max(64),
                None => return usage(),
            }
        } else if argument == "--yaw" {
            match arguments
                .next()
                .and_then(|value| value.to_string_lossy().parse::<f32>().ok())
                .filter(|value| value.is_finite())
            {
                Some(value) => yaw = value,
                None => return usage(),
            }
        } else if argument == "--pitch" {
            match arguments
                .next()
                .and_then(|value| value.to_string_lossy().parse::<f32>().ok())
                .filter(|value| value.is_finite())
            {
                Some(value) => pitch = value,
                None => return usage(),
            }
        } else if argument == "--limit" {
            match arguments
                .next()
                .and_then(|value| parse_bytes(&value.to_string_lossy()))
            {
                Some(value) => limit = value,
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
    println!(
        "{}: {} streams, {} inflated, {} unread",
        archive.display(),
        carved.stream_count(),
        size(carved.inflated),
        size(carved.unread)
    );
    let mut reader = match BinaryReader::open(&archive) {
        Ok(reader) => reader,
        Err(error) => {
            eprintln!("{}: {error}", archive.display());
            return ExitCode::FAILURE;
        }
    };
    let Some(candidate) = find_page(&carved, &mut reader, wanted) else {
        eprintln!("no graphics page with meshlet triangles found");
        return ExitCode::FAILURE;
    };
    if list {
        return ExitCode::SUCCESS;
    }
    let triangles = candidate.page.triangles.len();
    let canvas = render(&candidate.page, width, height, yaw, pitch);
    let (width, height, rgb) = canvas.downsample();
    if let Err(error) = write_png(&out, width, height, &rgb) {
        eprintln!("{}: {error}", out.display());
        return ExitCode::FAILURE;
    }
    println!(
        "rendered blob {} of stream 0x{:X}: {} vertices, {} triangles -> {} ({}x{})",
        candidate.blob,
        candidate.stream,
        candidate.page.mesh.vertex_count,
        triangles,
        out.display(),
        width,
        height
    );
    ExitCode::SUCCESS
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}
