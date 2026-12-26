use super::{BTreeMap, Category, Dimensions, GROUPS, LEGACY, Manifest, Path, Recipe, VERSION};
use std::fs;

fn legacy(dir: &Path) -> Result<Manifest<Recipe>, String> {
    if !dir.ends_with(LEGACY) {
        return Err("No generated texture set".into());
    }
    let completed = match fs::read_to_string(dir.join("ready")).as_deref() {
        Ok("terrain") => vec![Category::Terrain],
        Ok("sprites") => GROUPS[1..].to_vec(),
        Ok("x4plus") => vec![Category::All],
        _ => return Err("Missing legacy completion marker".into()),
    };
    let text = fs::read_to_string(dir.join("recipe")).unwrap_or_else(|_| "4 x4plus 100 1 0".into());
    let fields = text.split_whitespace().collect::<Vec<_>>();
    let [scale, model, strength, passes, sharpen] = fields.as_slice() else {
        return Err("Invalid legacy recipe".into());
    };
    let number = |v: &str| v.parse::<u8>().map_err(|e| e.to_string());
    let recipe = Recipe {
        model: (*model).into(),
        scale: number(scale)?,
        strength: number(strength)?,
        passes: number(passes)?,
        sharpen: number(sharpen)?,
    };
    Ok(Manifest {
        version: VERSION,
        recipe,
        completed,
        models: BTreeMap::new(),
        replacing: Vec::new(),
    })
}

#[cfg(feature = "clap")]
fn generated(dir: &Path) -> Result<Manifest<Recipe>, String> {
    if dir.join("manifest.toml").exists() {
        Manifest::read(dir)
    } else {
        legacy(dir)
    }
}

pub(super) fn read_set(dir: &Path) -> Result<Manifest<Dimensions>, String> {
    if dir.join("manifest.toml").exists() {
        return Manifest::read(dir);
    }
    let old = legacy(dir)?;
    Ok(Manifest {
        version: VERSION,
        recipe: Dimensions {
            scale: old.recipe.scale,
        },
        completed: old.completed,
        models: old.models,
        replacing: old.replacing,
    })
}

#[cfg(feature = "clap")]
pub(super) use commands::open_set;
#[cfg(feature = "clap")]
pub use commands::{clean, status};
#[cfg(feature = "clap")]
mod commands {
    use super::*;
    use crate::offline::{candidates, directory};
    pub(in crate::offline) fn open_set(
        dir: &Path,
        recipe: &Recipe,
        models: &BTreeMap<Category, String>,
    ) -> Result<Manifest<Recipe>, String> {
        let mut m = if dir.try_exists().map_err(|e| e.to_string())? {
            generated(dir)?
        } else {
            Manifest {
                version: VERSION,
                recipe: recipe.clone(),
                completed: Vec::new(),
                models: BTreeMap::new(),
                replacing: Vec::new(),
            }
        };
        let mut expected = recipe.clone();
        expected.model.clone_from(&m.recipe.model);
        if m.recipe != expected {
            return Err("Set has different processing settings. Choose another --name.".into());
        }
        for (&group, model) in models {
            let known = m.models.get(&group).or_else(|| {
                (m.completed.contains(&group) || m.completed.contains(&Category::All))
                    .then_some(&m.recipe.model)
            });
            if known.is_some_and(|previous| previous != model) {
                if m.completed.contains(&Category::All) {
                    m.completed = GROUPS.to_vec();
                }
                m.completed.retain(|&c| c != group);
                if !m.replacing.contains(&group) {
                    m.replacing.push(group);
                }
            }
            m.models.insert(group, model.clone());
        }
        Ok(m)
    }

    fn output_file(path: &Path) -> bool {
        let Some((hash, shape)) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|s| s.strip_suffix(".png"))
            .and_then(|s| s.split_once('-'))
        else {
            return false;
        };
        hash.len() == 16
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && shape
                .split_once('x')
                .is_some_and(|(w, h)| w.parse::<u32>().is_ok() && h.parse::<u32>().is_ok())
    }

    fn files(dir: &Path) -> Result<Vec<std::path::PathBuf>, String> {
        let mut paths = Vec::new();
        for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if !path.is_symlink() && path.is_file() && output_file(&path) {
                paths.push(path);
            }
        }
        Ok(paths)
    }

    /// List generated sets without opening the game archives.
    ///
    /// # Errors
    /// Returns an error when the files in a set cannot be inspected.
    pub fn status(cache: &Path) -> Result<(), String> {
        let mut count = 0;
        for name in candidates(cache) {
            let Ok(dir) = directory(cache, &name) else {
                continue;
            };
            if !dir.exists() {
                continue;
            }
            let Ok(data) = read_set(&dir) else {
                eprintln!("{name}: unrecognized texture set, skipped");
                continue;
            };
            let paths = files(&dir)?;
            let mut bytes = 0u64;
            for path in &paths {
                let metadata = fs::metadata(path).map_err(|e| e.to_string())?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    bytes += metadata.blocks() * 512;
                }
                #[cfg(not(unix))]
                {
                    bytes += metadata.len();
                }
            }
            count += 1;
            println!(
                "{name} · {}× · {} PNGs · {:.2} MiB · {}",
                data.recipe.scale,
                paths.len(),
                f64::from(u32::try_from(bytes / 1024).unwrap_or(u32::MAX)) / 1024.0,
                dir.display()
            );
            let meta = generated(&dir).ok();
            for group in GROUPS {
                let done =
                    data.completed.contains(&Category::All) || data.completed.contains(&group);
                let model = data.models.get(&group);
                if done || model.is_some() {
                    let source = model
                        .or_else(|| meta.as_ref().map(|m| &m.recipe.model))
                        .map_or("external", String::as_str);
                    println!(
                        "  {}  {source}{}",
                        group.label(),
                        if done { "" } else { " (pending)" }
                    );
                }
            }
        }
        if count == 0 {
            println!("No generated texture sets.");
        }
        Ok(())
    }

    /// Remove generated PNGs and their metadata. Leave other cache content alone.
    ///
    /// # Errors
    /// Returns an error for an invalid selection or a file that cannot be removed.
    pub fn clean(cache: &Path, name: Option<&str>, all: bool) -> Result<(), String> {
        let names = match (name, all) {
            (Some(n), false) => vec![n.to_owned()],
            (None, true) => candidates(cache),
            _ => return Err("Choose --name NAME or --all".into()),
        };
        for name in names {
            let dir = directory(cache, &name)?;
            if generated(&dir).is_err() {
                if all {
                    continue;
                }
                return Err(format!("No generated set named {name}"));
            }
            let paths = files(&dir)?;
            for path in &paths {
                fs::remove_file(path).map_err(|e| e.to_string())?;
            }
            for file in ["manifest.toml", "ready", "recipe"] {
                if file != "manifest.toml" && !dir.ends_with(LEGACY) {
                    continue;
                }
                let path = dir.join(file);
                if path.is_file() {
                    fs::remove_file(path).map_err(|e| e.to_string())?;
                }
            }
            if fs::read_dir(&dir)
                .map_err(|e| e.to_string())?
                .next()
                .is_none()
            {
                fs::remove_dir(&dir).map_err(|e| e.to_string())?;
            }
            println!("Removed {name} ({} textures)", paths.len());
        }
        Ok(())
    }

    #[test]
    fn clean_scopes_removal_to_generated_files() {
        let cache = std::env::temp_dir().join(format!("regent-clean-{}", std::process::id()));
        fs::create_dir(&cache).unwrap();
        let recipe = Recipe {
            model: "remacri".into(),
            scale: 4,
            strength: 100,
            passes: 1,
            sharpen: 0,
        };
        let models = BTreeMap::from([
            (Category::Trees, "forest".to_owned()),
            (Category::Decorations, "remacri".to_owned()),
        ]);
        let png = "0123456789abcdef-16x8.png";
        for name in ["first", "second"] {
            let dir = directory(&cache, name).unwrap();
            let m = open_set(&dir, &recipe, &models).unwrap();
            fs::create_dir_all(&dir).unwrap();
            m.save(&dir).unwrap();
            assert_eq!(generated(&dir).unwrap().models, models);
            fs::write(dir.join(png), []).unwrap();
        }
        let first = directory(&cache, "first").unwrap();
        let second = directory(&cache, "second").unwrap();
        fs::write(second.join("notes.png"), []).unwrap();
        assert!(clean(&cache, None, false).is_err());
        assert!(clean(&cache, Some("../"), false).is_err());
        clean(&cache, Some("first"), false).unwrap();
        assert!(!first.exists());
        assert!(second.join(png).exists());
        clean(&cache, None, true).unwrap();
        assert!(!second.join(png).exists());
        assert!(second.join("notes.png").exists());
        fs::remove_dir_all(cache).unwrap();
    }
}
