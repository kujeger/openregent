# The art service: one lookup for every interface picture

`regent_draw::art` loads, scales, caches and replaces every picture
openregent and `regent_viewer` draw: panels, menus, the quest map and the
game view's sprites. No other code fetches a picture, so one rule (blank
frames, pixel snapping, stand-ins) holds everywhere. Two tests hold that:
`only_the_art_service_loads_interface_art` and
`only_the_art_service_makes_world_sprites` (`regent_draw/tests/art_service.rs`).
Save thumbnails and the minimap are their own textures.

## The design

```text
 draw code ──Want { picture, size, look }──> Art ──> Ready(texture)
                                              │       Pending(stand-in)
                    ┌─────────────────────────┼──────────────────────┐
                    ▼                         ▼                      ▼
             original archives        derived variants          overrides
             (catalogue, frames;      (xBRZ 2/3/4×, shrink,     (user folder)
              blank frames none)       tones, lit look, tiles)
                    └──────────── memory cache ── disk cache ────────┘
```

- **Key:** a typed `Want`: the picture (record, set, slot, frame, or a
  tile, or a derived source such as a map level or portrait), the target
  size in physical pixels, and the look (tone, glow, clip). `Want::of`
  names the source: an `art::ArtSource`, a hash of the archive paths, as
  ids repeat across archives (base and expansion `AP29` differ).
- **Answer:** `Ready(texture)` or `Pending(stand-in)`. The stand-in is
  the held size nearest by area, else the plain picture. A picture cached
  on disk with no stand-in is made at once (`disk::at_once`); otherwise in
  the task pool.
- **Policy in one place:** factor choice (`ui_upscale`), shrink, pixel
  snapping of a placed rect (`Snap::Edges` for menus, `Snap::Corner` for
  panels), the blank-frame rule (`FrameSource`), budgets, invalidation
  (pixel hash plus method version), dropping unused sizes.
- **Sources:** one `art::Art`, a Bevy resource. `Art::take` and `put`
  move one source's `art::Entries` to and from a shelf, so dropping a
  dataset's game art keeps the menus'; the menus' sources are pinned. A
  source's sized textures age only while it is drawn. Pictures are
  decoded again from their catalogue as asked; nothing else holds pixels.
- **Two front ends** over one shared layer: `art::ui` gives egui texture
  ids and window rectangles (`Art::get` takes a `Place`: a page's scale
  and origin); `art::world::Sprites` makes and keeps, per source, each
  tile's materials, each piece's layers, palette swaps (tints, a
  particle's glow, the fog's darkening) and the cursor's images. The
  map's scatter draws through it too.
- **Quest map levels** (`art/levels.rs`): levels ½×–4×, their tiles and
  lit patches are derived sources. A level is one disk file of its tiles
  and patches; the table and the map's own level are made from the
  menus' start, then 2× ahead; up to 2× kept for the session, 4× dropped
  off the map.
- **Disk cache:** LZ4 blocks of egui's pixels in parts of 1024 px behind
  a header (`disk::Header`), read in parallel. openregent gives the
  directory (`Art::cached`). Uploads are capped at 32 MB a frame. A warm
  2× quest map level loads in 12–35 ms.
- **Overrides:** `$XDG_DATA_HOME/openregent/art/`, files named as
  `regent_cli ui-dump` writes them (`regent_core::view::picture_file`),
  replace pictures (`regent_draw::art::over`). Quest map levels take no
  override: downloadable quests paste their buildings at the original
  map's pixels. See [game.md](game.md).
- **Stats:** `art::Stats`, from `Art::stats`. Log lines go through
  `tracing`; openregent sets the subscriber.

The service takes plain numbers, not openregent's types.

## Optional world texture detail

Choosing a prepared [texture set](enhancements.md) adds an RGB
texture for prepared frames. The game reads cached PNGs off the main
thread and uses original art for missing or damaged entries. Only the
offline command runs inference. No model weights ship with the game.
The shader keeps coverage and special operations on the index page. Palette
variants, translucent effects and UI pictures do not use the RGB page.

### Preprocess with Full x4plus

Build the standalone command with `cargo build --release -p preprocess-textures`
or run it directly with `cargo run --release -p preprocess-textures -- status`.
The examples assume the release binary is on PATH. Only preview capture
needs an `openregent` executable beside it. To capture new scenes, build
that executable first with `cargo build --release -p openregent`.

Run `preprocess-textures generate` to prepare a set. It reads
the base and expansion archives from the configured HD installation.
The default is all eligible world art. To populate one category, run
one of these commands.

```sh
preprocess-textures generate --category terrain
preprocess-textures generate --category buildings
preprocess-textures generate --category heroes+monsters
preprocess-textures generate --category trees
preprocess-textures generate --category decorations
preprocess-textures generate --category effects
```

Use `--name` to create a separate set or extend an existing one.
The default name is `enhanced`. For example, these two runs prepare
a single set with terrain and buildings.

```sh
preprocess-textures generate --name landscape --category terrain
preprocess-textures generate --name landscape --category buildings
```

The character category includes every character's world animations.
Trees are the standing trees recognized by the wind system. Decorations
cover other general objects such as rocks, ponds, ruins and lava vents.
Effects include eligible solid frames from projectiles, overlays and particles.
The command follows attached effects and shares identical inputs between
categories. Interface art, palette effects and translucent rendering
keep their existing paths.

The example uses Remacri for all categories except trees, which use Forest.
Repeat `--category-model` for additional exceptions.
With only `--category-model` overrides and no `--model`, generation targets
only the listed categories. Changing a category's model overwrites its PNGs.
An interrupted model switch restarts that category on the next attempt.
Progress counts unique input pixels overall and within each category.
The status command lists sets, PNG counts, disk usage and each category's
model. Clean removes generated textures and metadata for one set or all
sets, leaving downloaded weights and preview captures in place.

```sh
cargo run --release -p preprocess-textures -- generate --name woodland \
  --model remacri --category-model trees=forest
preprocess-textures status
preprocess-textures clean --name woodland
preprocess-textures clean --all
```

Use `--preview` to compare the original Royal Palace, Royal Gardens,
Day of Reckoning, Magic Bazaar and Wizards Guild crops with one recipe.
The preview uses the same filter on rendered RGB, so it approximates
the result of filtering individual textures before composition.
It writes `preview.png` in the current directory and caches the captures
under `preview-v1/` in the upscale cache. No source checkout is required.
Capturing scenes uses the embedded screenshot helper with Bash on macOS
or Bash, cage, wlr-randr and timeout on Linux. Windows users can run the
preprocessor without preview.

```sh
preprocess-textures generate --preview --model anime-6b --strength 125 --scale 2 --passes 2 --sharpen 25
```

Replace `--preview` with `--name my-set` to prepare those settings for play.
Use the same settings when extending a set. Strength and sharpening take
percentages from 0 to 200 (defaults 100 and 0). Scale is 2 or 4 (default 4).
A second pass downsamples the first prediction to input size before rerunning.

Choose `x4plus` (default), `anime-6b`, `realesr-animevideov3`, `sgi`,
`riven`, `remacri`, `forest` or `rebout`. The latter
five use Spandrel. Forest downloads require tar with RAR support.
The worker downloads the selected checkpoint
on first use and reuses it under `models/` in the upscale cache.
Pass `--weights FILE` to supply it locally. Both paths check SHA-256.
Install [uv](https://docs.astral.sh/uv/) on PATH before preprocessing.
The first run needs network access to provision PyTorch, NumPy and Pillow.
With those packages cached, set `UV_OFFLINE=1` and supply the official
checkpoint with `--weights` or reuse the verified download. The worker
uses Metal when available with FP16 for compatible models and CPU FP32 otherwise. Gameplay needs
none of these dependencies.

By default Full x4plus runs once at 100% strength and stores the native 4×
RGB prediction as a lossless PNG. Allow several GiB for a full set.
Under the game cache, `upscale/texture-sets/<name>/manifest.toml` records
the format version, settings and completed categories. Adjacent PNGs
are keyed by input RGB hash and dimensions. Rerun with the same options
after an interruption to reuse completed files. The original game
archives are untouched.

Other tools can supply a set. The renderer reads only the version,
completed categories and output scale. For example, a 2× terrain set uses

```toml
version = 1
completed = ["terrain"]

[recipe]
scale = 2
```

Save 8-bit RGB PNGs at 2× or 4× the source dimensions, named
`<hash>-<width>x<height>.png` using the **source** dimensions. The hash is
64-bit FNV-1a in 16 lowercase hex digits over the original row-major RGB
bytes. For indexed sprites use the same palette and edge fill as
[the shared `sprite_rgb` helper](../../crates/preprocess-textures/src/lib.rs).
The built-in worker also records model
settings to check that resumed runs match.

In Enhancements, choose **Texture set** and save. **Original** uses the
source artwork. The dropdown lists completed sets with usable images,
including sets with just one category. The list is collected on first use.
The selection applies when starting a map or loading a save. Missing sets
fall back to Original. The game stores the alias as `texture_set` in
`[enhancements]`. Use `--texture-set woodland` or `--texture-set Original`
for one run.

The renderer restores alpha and special operations from the source art.
Terrain detail drops to 2× or lower for distant views to fit the sheet
budget. Missing frames use the original art. A terrain-only set leaves
sprites on the ordinary rendering path.
