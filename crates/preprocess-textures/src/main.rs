use clap::Parser;
use regent_core::content::dataset::{BASE_DEFINITIONS, EXPANSION_DEFINITIONS};
use std::path::PathBuf;
use std::process::ExitCode;
#[derive(clap::Parser)]
#[command(version, about = "Manage offline OpenRegent texture sets")]
enum Textures {
    /// Prepare a named texture set or preview one model
    Generate {
        #[arg(long, value_enum, default_value = "all")]
        category: regent_textures::Category,
        #[arg(long, default_value=regent_textures::DEFAULT_SET)]
        name: String,
        #[command(flatten)]
        options: regent_textures::Options,
    },
    /// List generated sets, categories, models and disk usage
    Status,
    /// Remove generated textures, retaining checkpoints and preview captures
    Clean {
        #[arg(long, required_unless_present = "all", conflicts_with = "all")]
        name: Option<String>,
        #[arg(long)]
        all: bool,
    },
}

fn install() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("MAJESTY_HD").filter(|p| !p.is_empty()) {
        return Ok(path.into());
    }
    if let Some(config) = dirs::config_dir()
        .map(|p| p.join("openregent/config.toml"))
        .filter(|p| p.is_file())
    {
        let text = std::fs::read_to_string(config).map_err(|e| e.to_string())?;
        let table: toml::Table = toml::from_str(&text).map_err(|e| e.to_string())?;
        if let Some(hd) = table
            .get("paths")
            .and_then(|p| p.get("majesty_hd"))
            .and_then(toml::Value::as_str)
            .filter(|p| !p.is_empty())
        {
            return Ok(hd.into());
        }
    }
    [
        dirs::data_dir().map(|d| d.join("openregent/data")),
        std::env::current_dir().ok(),
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(PathBuf::from)),
    ]
    .into_iter()
    .flatten()
    .find(|d| {
        [BASE_DEFINITIONS, EXPANSION_DEFINITIONS, "Quests/Maj.qdd"]
            .iter()
            .any(|f| d.join(f).is_file())
    })
    .ok_or_else(|| "Set MAJESTY_HD to the Majesty Gold HD installation".into())
}

fn run(action: Textures) -> Result<(), String> {
    let cache = dirs::cache_dir()
        .ok_or("No cache directory")?
        .join("openregent/upscale");
    match action {
        Textures::Generate {
            category,
            options,
            name,
        } => regent_textures::preprocess(&install()?, &cache, category, &options, &name),
        Textures::Status => regent_textures::status(&cache),
        Textures::Clean { name, all } => regent_textures::clean(&cache, name.as_deref(), all),
    }
}
fn main() -> ExitCode {
    match run(Textures::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
