//! Offline texture cache. Inputs use the same palette and edge fill as play.
use regent_core::data::fnv;
use std::{collections::BTreeMap, io::Cursor, path::Path};
const VERSION: u8 = 1;
const LEGACY: &str = "realesrgan-x4plus-100-4x-1-v1";
pub const DEFAULT_SET: &str = "enhanced";
const SETS: &str = "texture-sets";

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && !matches!(name, "." | "..")
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
}

pub(super) fn directory(cache: &Path, name: &str) -> Result<std::path::PathBuf, String> {
    if !valid_name(name) {
        return Err("Use a nonempty texture set name without path separators, surrounding whitespace or control characters".into());
    }
    let base = cache.join(SETS);
    let dir = base.join(name);
    let old = if name == DEFAULT_SET {
        cache.join(LEGACY)
    } else {
        dir.join(LEGACY)
    };
    if base.is_symlink() || dir.is_symlink() || old.is_symlink() {
        return Err(format!("Refusing linked texture set {name}"));
    }
    if !dir.join("manifest.toml").exists()
        && (old.join("ready").is_file() || old.join("manifest.toml").is_file())
    {
        return Ok(old);
    }
    Ok(dir)
}

// A completion marker alone can survive a manually emptied cache. Validate
// one real frame; each remaining frame is checked on demand.
pub(super) fn available(dir: &Path) -> Option<Manifest<Dimensions>> {
    let manifest = read_set(dir).ok()?;
    if manifest.completed.is_empty() || !matches!(manifest.recipe.scale, 2 | 4) {
        return None;
    }
    let factor = usize::from(manifest.recipe.scale);
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            let file = entry.file_name();
            let Some((hash, shape)) = file
                .to_str()
                .and_then(|s| s.strip_suffix(".png"))
                .and_then(|s| s.split_once('-'))
            else {
                return false;
            };
            if hash.len() != 16 || u64::from_str_radix(hash, 16).is_err() {
                return false;
            }
            let Some((w, h)) = shape.split_once('x') else {
                return false;
            };
            let (Ok(w), Ok(h)) = (w.parse::<usize>(), h.parse::<usize>()) else {
                return false;
            };
            (1..=2048).contains(&w)
                && (1..=2048).contains(&h)
                && load(&entry.path(), w, h, factor).is_some()
        })
        .then_some(manifest)
}

#[must_use]
fn candidates(cache: &Path) -> Vec<String> {
    let mut names = vec![DEFAULT_SET.to_owned()];
    for entry in std::fs::read_dir(cache.join(SETS))
        .into_iter()
        .flatten()
        .flatten()
    {
        if let Ok(name) = entry.file_name().into_string()
            && name != DEFAULT_SET
            && valid_name(&name)
        {
            names.push(name);
        }
    }
    names[1..].sort();
    names
}

#[must_use]
pub fn names(cache: &Path) -> Vec<String> {
    let mut names = candidates(cache);
    names.retain(|name| directory(cache, name).is_ok_and(|dir| available(&dir).is_some()));
    names
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(feature = "clap", derive(clap::ValueEnum))]
pub enum Category {
    All,
    Terrain,
    Buildings,
    #[cfg_attr(feature = "clap", value(name = "heroes+monsters"))]
    #[serde(rename = "heroes+monsters")]
    HeroesMonsters,
    Trees,
    Decorations,
    Effects,
}

const GROUPS: [Category; 6] = [
    Category::Terrain,
    Category::Buildings,
    Category::HeroesMonsters,
    Category::Trees,
    Category::Decorations,
    Category::Effects,
];

#[cfg(feature = "clap")]
impl Category {
    const fn label(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Terrain => "terrain",
            Self::Buildings => "buildings",
            Self::HeroesMonsters => "heroes+monsters",
            Self::Trees => "trees",
            Self::Decorations => "decorations",
            Self::Effects => "effects",
        }
    }
}

pub(super) fn filename(rgb: &[[u8; 3]], w: usize) -> String {
    let hash = fnv::fold(fnv::START, rgb.as_flattened().iter().copied());
    format!("{hash:016x}-{w}x{}.png", rgb.len() / w)
}

pub(super) fn load(path: &Path, w: usize, h: usize, factor: usize) -> Option<Vec<[u8; 4]>> {
    let bytes = std::fs::read(path).ok()?;
    let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().ok()?;
    let info = reader.info();
    if info.width as usize != factor * w
        || info.height as usize != factor * h
        || info.color_type != png::ColorType::Rgb
        || info.bit_depth != png::BitDepth::Eight
    {
        return None;
    }
    let mut buf = vec![0; w * h * factor * factor * 3];
    reader.next_frame(&mut buf).ok()?;
    reader.finish().ok()?;
    Some(
        buf.as_chunks::<3>()
            .0
            .iter()
            .map(|p| [p[0], p[1], p[2], 255])
            .collect(),
    )
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "clap", derive(clap::Args))]
pub(super) struct Recipe {
    #[cfg_attr(feature = "clap", arg(skip))]
    pub model: String,
    /// Enhancement strength in percent
    #[cfg_attr(feature="clap", arg(long, default_value_t=100, value_parser=clap::value_parser!(u8).range(0..=200)))]
    pub strength: u8,
    /// Output scale, 2 or 4
    #[cfg_attr(feature = "clap", arg(long, default_value_t = 4))]
    pub scale: u8,
    #[cfg_attr(feature="clap", arg(long, default_value_t=1, value_parser=clap::value_parser!(u8).range(1..=2)))]
    pub passes: u8,
    /// Unsharp mask amount in percent
    #[cfg_attr(feature="clap", arg(long, default_value_t=0, value_parser=clap::value_parser!(u8).range(0..=200)))]
    pub sharpen: u8,
}

// Rendering only needs the scale. Other generators may record different settings.
#[derive(serde::Deserialize)]
pub(super) struct Dimensions {
    pub scale: u8,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Manifest<R> {
    version: u8,
    pub recipe: R,
    pub completed: Vec<Category>,
    #[serde(default)]
    models: BTreeMap<Category, String>,
    // Until replacement succeeds, existing PNGs may still belong to the old model.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    replacing: Vec<Category>,
}

impl<R: serde::de::DeserializeOwned> Manifest<R> {
    fn read(dir: &Path) -> Result<Self, String> {
        let path = dir.join("manifest.toml");
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let data: Self = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if data.version != VERSION {
            return Err(format!("Unsupported texture set at {}", dir.display()));
        }
        Ok(data)
    }
}

#[cfg(feature = "clap")]
impl Manifest<Recipe> {
    fn save(&self, dir: &Path) -> Result<(), String> {
        let text = toml::to_string(self).map_err(|e| e.to_string())?;
        let tmp = dir.join(format!("manifest.{}.part", std::process::id()));
        std::fs::write(&tmp, text)
            .and_then(|()| std::fs::rename(tmp, dir.join("manifest.toml")))
            .map_err(|e| e.to_string())
    }
}

#[cfg(feature = "clap")]
mod generate;
mod management;
#[cfg(feature = "clap")]
pub use generate::{Options, preprocess};
use management::read_set;
#[cfg(feature = "clap")]
pub use management::{clean, status};

#[cfg(all(test, feature = "clap"))]
mod tests {
    use super::*;
    use crate::TextureSet;

    #[test]
    fn only_a_ready_profile_selects_fourfold_rgb_and_preserves_coverage() {
        let root = std::env::temp_dir().join(format!("offline-{}", std::process::id()));
        let dir = directory(&root, DEFAULT_SET).unwrap();
        let mut manifest = Manifest {
            version: VERSION,
            recipe: Recipe {
                scale: 4,
                model: "x4plus".into(),
                strength: 100,
                passes: 1,
                sharpen: 0,
            },
            completed: vec![Category::All],
            models: BTreeMap::new(),
            replacing: Vec::new(),
        };
        std::fs::create_dir_all(&dir).unwrap();
        let rgb = [[10, 20, 30], [50, 60, 70]];
        let path = dir.join(filename(&rgb, 2));
        let mut data = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut data, 8, 4);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&[42; 96])
                .unwrap();
        }
        std::fs::write(&path, &data).unwrap();
        assert!(TextureSet::named(&root, DEFAULT_SET).is_none());
        assert!(load(&path, 1, 2, 4).is_none());
        manifest.save(&dir).unwrap();
        assert_eq!(names(&root), ["enhanced"]);
        let terrain = directory(&root, "terrain only").unwrap();
        std::fs::create_dir_all(&terrain).unwrap();
        // An external generator only needs to describe its output.
        std::fs::write(
            terrain.join("manifest.toml"),
            r#"version = 1
completed = ["terrain"]
[recipe]
scale = 4
"#,
        )
        .unwrap();
        assert!(Manifest::<Recipe>::read(&terrain).is_err());
        assert_eq!(names(&root), ["enhanced"]);
        std::fs::write(terrain.join(filename(&rgb, 2)), &data).unwrap();
        assert_eq!(names(&root), ["enhanced", "terrain only"]);
        let partial = TextureSet::named(&root, "terrain only").unwrap();
        assert!(!partial.has_sprites() && partial.has_terrain());
        assert!(partial.ground(&[0; 8], 2).is_none());
        assert!(TextureSet::named(&root, "absent").is_none());
        assert!(directory(&root, "../other").is_err());
        assert!(directory(&root, "").is_err());
        manifest.completed = vec![Category::Terrain];
        manifest.recipe.scale = 2;
        manifest.save(&terrain).unwrap();
        assert!(TextureSet::named(&root, "terrain only").is_none());
        let mut two = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut two, 4, 2);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&[42; 24])
                .unwrap();
        }
        std::fs::write(terrain.join(filename(&rgb, 2)), two).unwrap();
        let partial = TextureSet::named(&root, "terrain only").unwrap();
        assert_eq!(partial.scale(), 2);
        assert_eq!(
            partial
                .ground(&[10, 20, 30, 17, 50, 60, 70, 230], 2)
                .unwrap()
                .len(),
            32
        );
        std::fs::remove_dir_all(terrain).unwrap();
        let textures = TextureSet::named(&root, DEFAULT_SET).unwrap();
        let pixels = textures
            .ground(&[10, 20, 30, 17, 50, 60, 70, 230], 2)
            .unwrap();
        assert_eq!(pixels.len(), 128);
        for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(*p, [42, 42, 42, if i % 8 < 4 { 17 } else { 230 }]);
        }
        std::fs::write(&path, &data[..data.len() / 2]).unwrap();
        assert!(load(&path, 2, 1, 4).is_none());
        assert!(textures.load_rgb(&rgb, 2).is_none());
        assert_eq!(names(&root), Vec::<String>::new());
        std::fs::remove_dir_all(root).unwrap();
    }
}
