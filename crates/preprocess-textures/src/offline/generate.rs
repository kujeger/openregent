use super::{Category, GROUPS, Recipe, directory, filename, load, management::open_set};
use crate::{ground_rgb, sprite_rgb};
use regent_core::content::{
    dataset::{Bytecode, Datasets, Install},
    imagery,
    terrain::Terrain,
    unit::Unit,
};
use regent_core::data::{
    catalogue::{Catalogue, Library},
    desc::UnitKind,
};
use regent_core::view::{Sprite, raster::blend};
use std::{collections::BTreeMap, path::Path};
use std::{
    collections::BTreeSet,
    io::Write,
    process::{Command, Stdio},
};

/// Same-size frames share a GPU dispatch, with a separate batch dimension.
type Batch = BTreeMap<(usize, usize), Vec<(String, Vec<[u8; 3]>)>>;

fn collect(
    cat: &Catalogue<'_>,
    category: Category,
    mut add: impl FnMut(usize, Vec<[u8; 3]>),
) -> Result<(), String> {
    if matches!(category, Category::All | Category::Terrain) {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "32.0, whole and positive"
        )]
        let tile = regent_core::data::settings::TILE_PIXELS as u16;
        let mut archives = BTreeSet::new();
        for (at, _) in cat.tagged(b"DTRN") {
            let terrain = Terrain::at(cat, at).map_err(|e| e.to_string())?;
            if let Some(t) = terrain.tileset
                && archives.insert(t.archive)
            {
                for i in 0..cat.chunk_len(t.archive, b"TILE") {
                    if let Some(Ok(f)) = Sprite::at(cat, t.archive, i)
                        && (f.width, f.height) == (tile, tile)
                    {
                        add(usize::from(f.width), ground_rgb(&f.rgba()));
                    }
                }
            }
        }
    }
    if category == Category::Terrain {
        return Ok(());
    }
    let wind: toml::Table = toml::from_str(include_str!("../../../regent_draw/data/wind.toml"))
        .map_err(|e| e.to_string())?;
    let trees = wind["trees"].as_table().ok_or("Missing tree table")?;
    let mut tiles = BTreeSet::new();
    let codes: BTreeSet<_> = cat.tagged(b"DUNT").map(|(_, r)| r.id).collect();
    for code in codes {
        let Some(unit) = Unit::find(cat, code) else {
            continue;
        };
        let unit = unit.map_err(|e| format!("{code}: {e}"))?;
        let group = match unit.kind {
            Some(UnitKind::Character) => Category::HeroesMonsters,
            Some(UnitKind::Building) => Category::Buildings,
            Some(UnitKind::General) if trees.contains_key(code.trimmed()) => Category::Trees,
            Some(UnitKind::General) => Category::Decorations,
            _ => Category::Effects,
        };
        if category != Category::All && group != category {
            continue;
        }
        for set in &unit.animations {
            if !crate::world(set.kind) {
                continue;
            }
            for pose in &set.poses {
                tiles.extend(pose.frames.iter().filter_map(imagery::FrameSource::tile));
                for entry in &pose.effects {
                    if let Some(effect) = imagery::effect(cat, entry) {
                        for p in &effect.poses {
                            tiles.extend(p.frames.iter().filter_map(imagery::FrameSource::tile));
                        }
                    }
                }
            }
        }
    }
    for (archive, index) in tiles {
        let Some(frame) = Sprite::at(cat, archive, index) else {
            continue;
        };
        let f = frame.map_err(|e| e.to_string())?;
        let Some((data, palette)) = crate::indices(&f) else {
            continue;
        };
        if blend::alphas(f.mode, f.level, palette).is_some() {
            continue;
        }
        if let Some(rgb) = sprite_rgb(&data, usize::from(f.width), palette) {
            add(usize::from(f.width), rgb);
        }
    }
    Ok(())
}

#[derive(Clone, Debug, clap::Args)]
pub struct Options {
    /// Write preview.png in the current directory without modifying any texture set
    #[arg(long)]
    pub preview: bool,
    /// Official checkpoint to use instead of downloading
    #[arg(long)]
    pub weights: Option<std::path::PathBuf>,
    #[command(flatten)]
    recipe: Recipe,
    /// Base model (default x4plus). Omit with --category-model to update just the listed categories.
    #[arg(long, value_parser=MODELS)]
    model: Option<String>,
    /// Override a category's model, e.g. --category-model trees=forest (repeatable)
    #[arg(long, value_name="CATEGORY=MODEL", conflicts_with_all=["preview","weights"])]
    category_model: Vec<String>,
}

const MODELS: [&str; 8] = [
    "x4plus",
    "anime-6b",
    "realesr-animevideov3",
    "sgi",
    "riven",
    "remacri",
    "forest",
    "rebout",
];

fn worker(cache: &Path, options: &Options, model: &str) -> Command {
    let recipe = &options.recipe;
    let factor = recipe.scale;
    let selected = format!(
        "{factor} {} {} {} {}",
        model, recipe.strength, recipe.passes, recipe.sharpen
    );
    let worker = include_str!("../../../../tools/preprocess_textures.py");
    let mut cmd = Command::new("uv");
    cmd.args([
        "run",
        "--no-project",
        "--with",
        "torch>=2.6",
        "--with",
        "numpy",
        "--with",
        "pillow>=10.1",
    ]);
    if !MODELS[..3].contains(&model) {
        cmd.args(["--with", "spandrel==0.4.2"]);
    }
    cmd.args(["python", "-I", "-B", "-c"])
        .arg(worker)
        .arg(cache.join("models"))
        .arg(options.weights.as_deref().unwrap_or(Path::new("")))
        .arg(&selected);

    cmd
}

/// Prepare both datasets. A complete PNG is the unit of resumption.
///
/// # Errors
/// Returns an error for incompatible sets, unreadable game data or worker failures.
pub fn preprocess(
    hd: &Path,
    cache: &Path,
    category: Category,
    options: &Options,
    name: &str,
) -> Result<(), String> {
    let mut resolved = options.clone();
    resolved.recipe.model = options.model.clone().unwrap_or_else(|| "x4plus".into());
    let options = &resolved;
    let recipe = &options.recipe;
    let factor = usize::from(recipe.scale);
    if !matches!(factor, 2 | 4) {
        return Err("Expected scale 2 or 4".into());
    }
    if options.preview {
        let mut cmd = worker(cache, options, &recipe.model);
        let status = cmd
            .arg("--preview")
            .env(
                "OPENREGENT_SHOT_SCRIPT",
                include_str!("../../../../tools/shot.sh"),
            )
            .arg(
                std::env::current_exe()
                    .map_err(|e| e.to_string())?
                    .with_file_name(format!("openregent{}", std::env::consts::EXE_SUFFIX)),
            )
            .env("MAJESTY_HD", hd)
            .status()
            .map_err(|e| format!("Cannot start uv ({e}). Install uv and check PATH."))?;
        return if status.success() {
            Ok(())
        } else {
            Err(format!("Preview failed ({status})"))
        };
    }
    let models = plan(category, options)?;
    let dir = directory(cache, name)?;
    let mut manifest = open_set(&dir, recipe, &models)?;
    let mut jobs = inventory(hd, &dir, factor, &models, &manifest.replacing)?;
    let total: usize = jobs.values().map(|j| j.pixels).sum();
    if total == 0 {
        return Err("No matching textures found".into());
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    manifest.save(&dir)?;
    let mut before = 0;
    for (group, model) in models {
        let Some(job) = jobs.remove(&group) else {
            continue;
        };
        let pixels = job.pixels;
        let label = group.label();
        println!(
            "{name} · {label} · {model} · {pixels} input pixels, {} missing",
            job.missing()
        );
        if job.missing() != 0 {
            let mut cmd = worker(cache, options, &model);
            cmd.arg(&dir)
                .arg(job.missing().to_string())
                .arg(label)
                .arg(before.to_string())
                .arg(total.to_string())
                .arg(pixels.to_string())
                .arg(
                    (pixels
                        - job
                            .batches
                            .iter()
                            .map(|((w, h), items)| w * h * items.len())
                            .sum::<usize>())
                    .to_string(),
                );
            generate(cmd, job.batches)?;
        } else {
            let done = before + pixels;
            println!(
                "Overall {done}/{total} px ({}%) · {label} {pixels}/{pixels} px (100%)",
                done * 100 / total
            );
        }
        before += pixels;
        if !manifest.completed.contains(&group) && !manifest.completed.contains(&Category::All) {
            manifest.replacing.retain(|&c| c != group);
            manifest.completed.push(group);
            manifest.save(&dir)?;
        }
    }
    Ok(())
}

fn plan(category: Category, options: &Options) -> Result<BTreeMap<Category, String>, String> {
    let mut models = BTreeMap::new();
    for spec in &options.category_model {
        let (key, model) = spec
            .split_once('=')
            .ok_or("Expected --category-model CATEGORY=MODEL")?;
        let group = GROUPS
            .into_iter()
            .find(|c| c.label() == key)
            .ok_or_else(|| format!("Unknown category {key}"))?;
        if category != Category::All && group != category {
            return Err(format!("{key} is outside the selected category"));
        }
        if !MODELS.contains(&model) {
            return Err(format!(
                "Unknown model '{model}' for {key}. Valid models are {}.",
                MODELS.join(", ")
            ));
        }
        if models.insert(group, model.into()).is_some() {
            return Err(format!(
                "Duplicate model override for {key}. Specify each category once."
            ));
        }
    }
    if options.model.is_none() && !models.is_empty() {
        return Ok(models);
    }
    for group in GROUPS {
        if category == Category::All || group == category {
            models
                .entry(group)
                .or_insert_with(|| options.recipe.model.clone());
        }
    }
    Ok(models)
}

#[derive(Default)]
struct Job {
    batches: Batch,
    pixels: usize,
}

impl Job {
    fn missing(&self) -> usize {
        self.batches.values().map(Vec::len).sum()
    }
}

fn inventory(
    hd: &Path,
    dir: &Path,
    factor: usize,
    models: &BTreeMap<Category, String>,
    replacing: &[Category],
) -> Result<BTreeMap<Category, Job>, String> {
    let mut seen = BTreeSet::new();
    let mut jobs = BTreeMap::new();
    for dataset in [Datasets::Base, Datasets::Expansion] {
        let files = Install::new(hd, Bytecode::Install)
            .files(dataset)
            .map_err(|e| e.to_string())?
            .archives;
        let library = Library::from_files(&files).map_err(|e| e.to_string())?;
        let cat = library.catalogue().map_err(|e| e.to_string())?;
        for &group in models.keys() {
            collect(&cat, group, |w, rgb| {
                let h = rgb.len() / w;
                let file = filename(&rgb, w);
                if seen.insert(file.clone()) {
                    let job = jobs.entry(group).or_insert_with(Job::default);
                    job.pixels += rgb.len();
                    if replacing.contains(&group) || load(&dir.join(&file), w, h, factor).is_none()
                    {
                        job.batches.entry((w, h)).or_default().push((file, rgb));
                    }
                }
            })?;
        }
    }
    Ok(jobs)
}

fn generate(mut cmd: Command, batches: Batch) -> Result<(), String> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Cannot start uv ({e}). Install uv and check PATH."))?;
    let sent = send(
        child.stdin.take().ok_or("Worker input unavailable")?,
        batches,
    );
    let status = child.wait().map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!(
            "Texture preprocessing failed ({status}). Rerun to resume."
        ));
    }
    sent.map_err(|e| e.to_string())
}

fn send(mut input: impl Write, batches: Batch) -> std::io::Result<()> {
    for ((w, h), items) in batches {
        for chunk in items.chunks((65536 / (w * h)).clamp(1, 32)) {
            write!(input, "{w} {h}")?;
            for (name, _) in chunk {
                write!(input, " {name}")?;
            }
            writeln!(input)?;
            for (_, rgb) in chunk {
                input.write_all(rgb.as_flattened())?;
            }
        }
    }
    Ok(())
}
