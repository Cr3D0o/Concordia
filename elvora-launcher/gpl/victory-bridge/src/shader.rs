//! Shader-container reports, built on `victory-game`'s `sgd5` and
//! `shaderpack` parsers.
//!
//! Only metadata is reported: names, stage slots, hashes and sizes. Shader
//! programs are never unpacked or emitted, so a report cannot become a copy
//! of game code.

use serde::Serialize;
use victory_game::{sgd5, shaderpack};

use crate::{Failure, InputInfo, PROTOCOL, TOOL, TOOL_VERSION};

/// Caps keep one hostile or enormous container from producing a report
/// larger than the consumer can use. Every cap is reported as `omitted`.
const MAX_SHADERS: usize = 4_000;
const MAX_EFFECTS: usize = 2_000;
const MAX_PACK_ENTRIES: usize = 4_000;
/// Above this size, only a file that starts with the pack magic is searched
/// for a pack: scanning a whole multi-hundred-megabyte image for zlib streams
/// is not worth the seconds it costs.
const MAX_PACK_SEARCH_BYTES: usize = 512 * 1024 * 1024;

#[derive(Debug, Serialize)]
struct StageCount {
    stage: &'static str,
    shaders: usize,
}

#[derive(Debug, Serialize)]
struct ShaderEntry {
    stage: &'static str,
    name: Option<String>,
    kind: u8,
    record_offset: usize,
    unpacked_size: usize,
    hash: u64,
}

#[derive(Debug, Serialize)]
struct TechniqueReport {
    name: String,
    passes: usize,
}

#[derive(Debug, Serialize)]
struct EffectReport {
    name: String,
    techniques: Vec<TechniqueReport>,
    rasterizers: usize,
    depth_stencils: usize,
    blends: usize,
}

#[derive(Debug, Serialize)]
struct DatabaseReport {
    start: usize,
    end: usize,
    stages: Vec<StageCount>,
    shaders: Vec<ShaderEntry>,
    shaders_omitted: usize,
    effects: Vec<EffectReport>,
    effects_omitted: usize,
}

#[derive(Debug, Serialize)]
struct Sgd5Report {
    databases: Vec<DatabaseReport>,
}

#[derive(Debug, Serialize)]
struct GraphicsReport {
    key: u64,
    shader_hash: u64,
    pipeline_hash: u64,
    depth_stencil_hash: u64,
    rasterizer_hash: u64,
    blend_hash: u64,
    packet_bytes: usize,
    metadata_bytes: usize,
    /// The hardware stages this entry provides, in pack slot order.
    stages: Vec<&'static str>,
}

#[derive(Debug, Serialize)]
struct ComputeReport {
    shader_hash: u64,
    packet_bytes: usize,
    metadata_bytes: usize,
    program_bytes: usize,
}

#[derive(Debug, Serialize)]
struct PackReport {
    driver: String,
    compiler: String,
    fingerprint: u64,
    graphics: Vec<GraphicsReport>,
    graphics_omitted: usize,
    compute: Vec<ComputeReport>,
    compute_omitted: usize,
}

#[derive(Debug, Serialize)]
pub struct ShaderReport {
    protocol: u32,
    tool: &'static str,
    tool_version: &'static str,
    command: &'static str,
    input: InputInfo,
    sgd5: Option<Sgd5Report>,
    shader_pack: Option<PackReport>,
    /// Set when a candidate pack failed to parse but an SGD5 database in the
    /// same file did parse. The report is not silently missing a pack.
    pack_error: Option<String>,
}

fn database_report(database: sgd5::Database<'_>) -> DatabaseReport {
    let sgd5::Database {
        shaders,
        effects,
        start,
        end,
    } = database;
    let mut stages = Vec::with_capacity(sgd5::STAGES.len());
    let mut entries = Vec::new();
    let mut total_shaders = 0;
    for (slot, list) in shaders.into_iter().enumerate() {
        let stage = sgd5::STAGES[slot];
        total_shaders += list.len();
        stages.push(StageCount {
            stage,
            shaders: list.len(),
        });
        for shader in list {
            if entries.len() >= MAX_SHADERS {
                continue;
            }
            entries.push(ShaderEntry {
                stage,
                name: shader.record.name.map(str::to_owned),
                kind: shader.record.kind,
                record_offset: shader.record.offset,
                unpacked_size: shader.record.unpacked_size(),
                hash: shader.hash,
            });
        }
    }
    let total_effects = effects.len();
    let effects: Vec<EffectReport> = effects
        .iter()
        .take(MAX_EFFECTS)
        .map(|effect| EffectReport {
            name: effect.name.to_owned(),
            techniques: effect
                .techniques
                .iter()
                .map(|technique| TechniqueReport {
                    name: technique.name.to_owned(),
                    passes: technique.passes.len(),
                })
                .collect(),
            rasterizers: effect.rasterizers.len(),
            depth_stencils: effect.depth_stencils.len(),
            blends: effect.blends.len(),
        })
        .collect();
    DatabaseReport {
        start,
        end,
        stages,
        shaders_omitted: total_shaders.saturating_sub(entries.len()),
        shaders: entries,
        effects_omitted: total_effects.saturating_sub(effects.len()),
        effects,
    }
}

fn pack_report(pack: &shaderpack::Pack<'_>) -> PackReport {
    let mut graphics = Vec::new();
    let mut graphics_total: usize = 0;
    for entry in pack.graphics() {
        graphics_total += 1;
        if graphics.len() >= MAX_PACK_ENTRIES {
            continue;
        }
        graphics.push(GraphicsReport {
            key: entry.key,
            shader_hash: entry.shader_hash,
            pipeline_hash: entry.pipeline_hash,
            depth_stencil_hash: entry.depth_stencil_hash,
            rasterizer_hash: entry.rasterizer_hash,
            blend_hash: entry.blend_hash,
            packet_bytes: entry.packet.len(),
            metadata_bytes: entry.metadata.len(),
            stages: entry
                .stages
                .iter()
                .enumerate()
                .filter_map(|(slot, stage)| stage.map(|_| shaderpack::STAGES[slot]))
                .collect(),
        });
    }
    let mut compute = Vec::new();
    let mut compute_total: usize = 0;
    for entry in pack.compute() {
        compute_total += 1;
        if compute.len() >= MAX_PACK_ENTRIES {
            continue;
        }
        compute.push(ComputeReport {
            shader_hash: entry.shader_hash,
            packet_bytes: entry.packet.len(),
            metadata_bytes: entry.metadata.len(),
            program_bytes: entry.stage.program.len(),
        });
    }
    PackReport {
        driver: pack.driver().to_owned(),
        compiler: pack.compiler().to_owned(),
        fingerprint: pack.fingerprint(),
        graphics_omitted: graphics_total.saturating_sub(graphics.len()),
        graphics,
        compute_omitted: compute_total.saturating_sub(compute.len()),
        compute,
    }
}

pub fn report(bytes: &[u8], input: InputInfo) -> Result<ShaderReport, Failure> {
    // A container is reported only when its table parsed into at least one
    // database. A stray "SGD5" substring is not evidence of a container, and
    // records found by marker in an arbitrary file are not an inventory.
    let databases = sgd5::databases(bytes);
    let sgd5_report = if databases.is_empty() {
        None
    } else {
        Some(Sgd5Report {
            databases: databases.into_iter().map(database_report).collect(),
        })
    };

    // A file can hold both a database and something that looks like a pack. A
    // pack that fails to parse must not discard a database that did parse: the
    // pack error is fatal only when nothing else identified a container.
    let pack_candidate =
        if bytes.starts_with(shaderpack::MAGIC) || bytes.len() <= MAX_PACK_SEARCH_BYTES {
            shaderpack::find(bytes).map(|pack| {
                shaderpack::Pack::parse(&pack)
                    .map(|parsed| pack_report(&parsed))
                    .map_err(Failure::unsupported)
            })
        } else {
            None
        };
    let mut pack_error = None;
    let pack_report = match pack_candidate {
        Some(Ok(report)) => Some(report),
        Some(Err(error)) if sgd5_report.is_none() => return Err(error),
        Some(Err(error)) => {
            pack_error = Some(error.message().to_owned());
            None
        }
        None => None,
    };

    if sgd5_report.is_none() && pack_report.is_none() {
        return Err(Failure::unsupported(
            "not an SGD5 shader database and no shader pack was found",
        ));
    }

    Ok(ShaderReport {
        protocol: PROTOCOL,
        tool: TOOL,
        tool_version: TOOL_VERSION,
        command: "shader",
        input,
        sgd5: sgd5_report,
        shader_pack: pack_report,
        pack_error,
    })
}
