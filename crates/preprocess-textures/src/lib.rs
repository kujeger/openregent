//! Look up offline texture sets by RGB input so palette changes and
//! replacement art cannot accidentally reuse a different frame.

mod offline;
pub use offline::{Category, DEFAULT_SET, names};
#[cfg(feature = "clap")]
pub use offline::{Options, clean, preprocess, status};

use std::path::Path;
use std::sync::Arc;

use regent_core::data::{imag::SetKind, payload::Palette};
use regent_core::view::{Colour, Sprite, raster::shade};

pub const REALESRGAN_LICENSE: &str = include_str!("../../regent_draw/data/realesrgan/LICENSE");

/// Read-only texture set shared by terrain and sprite loaders.
#[derive(Clone, Debug, PartialEq)]
pub struct TextureSet {
    dir: Arc<Path>,
    scale: usize,
    terrain: bool,
    sprites: bool,
}

fn ground_rgb(rgba: &[u8]) -> Vec<[u8; 3]> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .map(|p| [p[0], p[1], p[2]])
        .collect()
}
fn sprite_rgb(indices: &[u8], width: usize, palette: &Palette) -> Option<Vec<[u8; 3]>> {
    let mut pixels: Vec<_> = indices
        .iter()
        .map(|&i| {
            let c = palette.colours[usize::from(i)];
            (i < 247).then_some([c.r, c.g, c.b])
        })
        .collect();
    extend(&mut pixels, width)
}

impl TextureSet {
    /// The selected offline set never synthesizes a missing frame at runtime.
    #[must_use]
    pub fn named(cache: &std::path::Path, name: &str) -> Option<Self> {
        let dir = offline::directory(cache, name).ok()?;
        let manifest = offline::available(&dir)?;
        Some(Self {
            dir: dir.into(),
            scale: usize::from(manifest.recipe.scale),
            terrain: manifest
                .completed
                .iter()
                .any(|c| matches!(c, Category::All | Category::Terrain)),
            sprites: manifest.completed.iter().any(|c| *c != Category::Terrain),
        })
    }

    #[must_use]
    pub const fn has_sprites(&self) -> bool {
        self.sprites
    }
    pub const fn has_terrain(&self) -> bool {
        self.terrain
    }
    pub const fn scale(&self) -> usize {
        self.scale
    }

    fn load_rgb(&self, rgb: &[[u8; 3]], width: usize) -> Option<Vec<[u8; 4]>> {
        offline::load(
            &self.dir.join(offline::filename(rgb, width)),
            width,
            rgb.len() / width,
            self.scale,
        )
    }

    /// Recreate the RGB input used to key each offline sprite.
    pub fn sprite(&self, indices: &[u8], width: usize, palette: &Palette) -> Option<Vec<[u8; 4]>> {
        let filled = sprite_rgb(indices, width, palette)?;
        self.load_rgb(&filled, width)
    }

    pub fn ground(&self, rgba: &[u8], width: usize) -> Option<Vec<u8>> {
        let pixels = ground_rgb(rgba);
        let scale = self.scale();
        let mut result = self.load_rgb(&pixels, width)?;
        for (i, p) in result.iter_mut().enumerate() {
            let base = i / (width * scale * scale) * width + i / scale % width;
            p[3] = rgba[4 * base + 3];
        }
        Some(result.into_flattened())
    }
}

/// Multi-source flood from the silhouette, one ring per step.
fn extend(pixels: &mut [Option<[u8; 3]>], width: usize) -> Option<Vec<[u8; 3]>> {
    let mut queue: std::collections::VecDeque<_> = pixels
        .iter()
        .enumerate()
        .filter_map(|(i, c)| c.map(|_| i))
        .collect();
    if queue.is_empty() {
        return None;
    }
    let len = pixels.len();
    while let Some(i) = queue.pop_front() {
        let mut fill = |j: usize| {
            if pixels[j].is_none() {
                pixels[j] = pixels[i];
                queue.push_back(j);
            }
        };
        if i % width != 0 {
            fill(i - 1);
        }
        if (i + 1) % width != 0 {
            fill(i + 1);
        }
        if i >= width {
            fill(i - width);
        }
        if i + width < len {
            fill(i + width);
        }
    }
    Some(pixels.iter().flatten().copied().collect())
}

/// Indexed pixels with transparent holes, shared by preprocessing and GPU upload.
#[must_use]
pub fn indices(frame: &Sprite) -> Option<(Vec<u8>, &Palette)> {
    if frame.width == 0 || frame.height == 0 {
        return None;
    }
    let Colour::Indexed { indices, palette } = &frame.colour else {
        return None;
    };

    let data: Vec<u8> = indices
        .iter()
        .zip(&frame.covered)
        .map(|(index, covered)| if *covered { *index } else { shade::TRANSPARENT })
        .collect();

    Some((data, palette))
}

/// Whether an animation belongs to the world sprite sheets.
#[must_use]
pub const fn world(kind: SetKind) -> bool {
    !matches!(
        kind,
        SetKind::Interface | SetKind::Minimap | SetKind::MapTexture { .. } | SetKind::UnitTexture
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extend_respects_rows_and_skips_empty_frames() {
        assert_eq!(extend(&mut [None; 6], 3), None);
        let a = [1, 2, 3];
        let b = [4, 5, 6];
        let mut pixels = [None, None, Some(a), None, Some(b), None];
        let filled = extend(&mut pixels, 3).unwrap();
        assert_eq!(filled[2], a);
        assert_eq!(filled[3], b); // not adjacent to the previous row's last pixel
        assert_eq!(filled[4], b);
    }
}
