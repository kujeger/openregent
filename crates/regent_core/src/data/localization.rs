//! External UTF-8 text, laid over the game's own `STRT` tables.
//!
//! A directory holds one folder per CAM archive, named as the archive
//! (`textdata.cam/`, `mx_textdata.cam/`), and inside it one TOML file per
//! table, its name the table's four characters (`GMTX.toml`,
//! `QUES.toml`). A top-level key is either a decimal index (`5`) or a
//! four-character key (`QU06`, `h001`); the value is the replacement
//! string.
//!
//! ```text
//! # textdata.cam/GMTX.toml
//! 5 = " (%d of %d hp, %d 金币)"
//! 10 = "已征募：%s"
//!
//! # mx_gpltext.cam/QUES.toml
//! QU06 = "清算之日"
//! ```
//!
//! The text is UTF-8 and may use TOML escapes and multiline strings.
//! Existing markup is kept as it was: `\u0001RRGGBB`, line breaks, and
//! `%s` / `%d` conversions. External text may write the colour marker as
//! `|cRRGGBB`. The original tables are not changed.
//!
//! Files are read in archive order: base archives, then those starting
//! `mx_`, each in name order. A later file replaces an earlier value for
//! the same table and key. TOML files directly in the directory are
//! accepted as a flat locale, before the archive folders.
//!
//! An `openregent.cam/ui.toml` holds `OpenRegent`'s own interface strings:
//! top-level keys are the English text shown in code and values their
//! translations. The font renderer asks for these before drawing a
//! complete string.
//!
//! An `openregent.cam/quests.toml` holds quest briefing overrides:
//! `"QU01.short"` and `"QU01.long"` are the quest's goal and background.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use toml::{Table, Value};

use super::FourCc;

/// How a localized entry is looked up: by the table's ordinal, or by its
/// four-character key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Entry {
    Index(usize),
    Key(FourCc),
}

/// Replacement strings loaded from an external directory.
#[derive(Debug, Clone, Default)]
pub struct Locale {
    entries: HashMap<(FourCc, Entry), Box<str>>,
    ui: HashMap<Box<str>, Box<str>>,
    briefs: HashMap<(Box<str>, bool), Box<str>>,
}

impl Locale {
    /// Read every `*.toml` file in `directory` and one level of folders
    /// below it.
    ///
    /// # Errors
    ///
    /// If the directory will not read, a file will not read or is not
    /// valid UTF-8 TOML, its file name is not a table id, or an entry is
    /// not a string or has neither a decimal index nor a four-character
    /// key.
    pub fn read_dir(directory: &Path) -> Result<Locale, String> {
        fn toml(path: &Path) -> bool {
            path.is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("toml"))
        }

        let entries =
            std::fs::read_dir(directory).map_err(|e| format!("{}: {e}", directory.display()))?;
        let mut paths = Vec::new();

        for entry in entries.flatten() {
            let path = entry.path();

            if toml(&path) {
                paths.push(path);
            } else if path.is_dir() {
                for entry in std::fs::read_dir(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))?
                    .flatten()
                {
                    let file = entry.path();

                    if toml(&file) {
                        paths.push(file);
                    }
                }
            }
        }

        paths.sort_by_key(|path| {
            let relative = path.strip_prefix(directory).unwrap_or(path);
            let mut parts = relative.components();
            let first = parts
                .next()
                .map(|p| p.as_os_str().to_string_lossy().into_owned());
            let nested = parts.next().is_some();
            let folder = if nested {
                first.unwrap_or_default()
            } else {
                String::new()
            };

            (
                folder.starts_with("mx_"),
                folder.to_ascii_lowercase(),
                relative.to_string_lossy().to_ascii_lowercase(),
            )
        });

        let mut locale = Locale::default();

        for path in paths {
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or_else(|| format!("{}: the table id is not UTF-8", path.display()))?;

            let text =
                std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;

            if stem.eq_ignore_ascii_case("ui") {
                locale
                    .add_ui_file(&text)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                continue;
            }

            if stem.eq_ignore_ascii_case("quests") {
                locale
                    .add_quest_file(&text)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                continue;
            }

            let table = FourCc::new(&stem.as_bytes().try_into().map_err(|_| {
                format!("{}: the table id is not four ASCII bytes", path.display())
            })?);

            locale
                .add_file(table, &text)
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }

        Ok(locale)
    }

    /// Add one table's TOML text, replacing values already held.
    ///
    /// # Errors
    ///
    /// A malformed file, a top-level value that is not a string, or a key
    /// that is neither a decimal index nor four ASCII characters.
    pub fn add_file(&mut self, table: FourCc, text: &str) -> Result<(), String> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let values: Table = toml::from_str(text).map_err(|e| e.to_string())?;

        for (key, value) in values {
            let entry = match key.parse::<usize>() {
                Ok(index) => Entry::Index(index),
                Err(_) if key.len() == 4 && key.is_ascii() => Entry::Key(FourCc::new(
                    key.as_bytes()
                        .try_into()
                        .map_err(|_| format!("entry key {key:?} is not four bytes"))?,
                )),
                Err(_) => {
                    return Err(format!(
                        "entry key {key:?} is neither a decimal index nor four ASCII characters"
                    ));
                }
            };
            let Value::String(value) = value else {
                return Err(format!("entry {key:?} is not a string"));
            };

            self.entries.insert((table, entry), value.into_boxed_str());
        }

        Ok(())
    }

    /// Add `OpenRegent`'s own English-to-local text entries.
    ///
    /// # Errors
    ///
    /// A malformed file, or a top-level value that is not a string.
    pub fn add_ui_file(&mut self, text: &str) -> Result<(), String> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let values: Table = toml::from_str(text).map_err(|e| e.to_string())?;

        for (source, value) in values {
            let Value::String(translation) = value else {
                return Err(format!("UI entry {source:?} is not a string"));
            };

            self.ui
                .insert(source.into_boxed_str(), translation.into_boxed_str());
        }

        Ok(())
    }

    /// Add quest briefing overrides: `KEY.short` is the goal and
    /// `KEY.long` the background.
    ///
    /// # Errors
    ///
    /// A malformed file, a key other than `KEY.short` or `KEY.long`, or
    /// a value that is not a string.
    pub fn add_quest_file(&mut self, text: &str) -> Result<(), String> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let values: Table = toml::from_str(text).map_err(|e| e.to_string())?;

        for (key, value) in values {
            let (quest, part) = key
                .rsplit_once('.')
                .ok_or_else(|| format!("quest brief key {key:?} is not KEY.short or KEY.long"))?;
            let long = match part {
                "short" => false,
                "long" => true,
                _ => {
                    return Err(format!(
                        "quest brief key {key:?} is not KEY.short or KEY.long"
                    ));
                }
            };
            if quest.is_empty() {
                return Err(format!("quest brief key {key:?} has no quest id"));
            }
            let Value::String(translation) = value else {
                return Err(format!("quest brief {key:?} is not a string"));
            };

            self.briefs
                .insert((quest.into(), long), translation.into_boxed_str());
        }

        Ok(())
    }

    /// The replacement for table `table`'s ordinal `index`.
    #[must_use]
    pub fn index(&self, table: &[u8; 4], index: usize) -> Option<&str> {
        self.entries
            .get(&(FourCc(*table), Entry::Index(index)))
            .map(Box::as_ref)
    }

    /// The replacement for table `table`'s four-character key `key`.
    #[must_use]
    pub fn key(&self, table: &[u8; 4], key: FourCc) -> Option<&str> {
        self.entries
            .get(&(FourCc(*table), Entry::Key(key)))
            .map(Box::as_ref)
    }

    /// The local text for one of `OpenRegent`'s own interface strings.
    #[must_use]
    pub fn ui(&self, source: &str) -> Option<&str> {
        self.ui.get(source).map(Box::as_ref)
    }

    /// The localized goal (`long == false`) or background (`long == true`)
    /// of quest `key`.
    #[must_use]
    pub fn brief(&self, key: &str, long: bool) -> Option<&str> {
        self.briefs.get(&(key.into(), long)).map(Box::as_ref)
    }

    /// Number of replacement strings held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// The locale installed for this process, if any.
static ACTIVE: OnceLock<Arc<Locale>> = OnceLock::new();

/// Install the process-wide locale. Only the first installation takes.
///
/// # Errors
///
/// A locale was installed already; returns the locale that was not used.
pub fn install(locale: Arc<Locale>) -> Result<(), Arc<Locale>> {
    ACTIVE.set(locale)
}

/// The process-wide locale chosen at startup.
#[must_use]
pub fn active() -> Option<Arc<Locale>> {
    ACTIVE.get().cloned()
}

/// Locate a complete `OpenRegent` interface string in the process locale.
#[must_use]
pub fn ui_text(source: &str) -> Option<&'static str> {
    ACTIVE.get()?.ui(source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("openregent-locale-{name}-{}", std::process::id()));

        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch directory");
        dir
    }

    #[test]
    fn a_locale_reads_utf8_by_index_and_key() {
        let dir = scratch("read-dir");
        std::fs::write(
            dir.join("GMTX.toml"),
            "5 = \" (%d of %d hp, %d 金币)\\n\"\n10 = \"已征募：%s\"\n",
        )
        .expect("a table");
        std::fs::write(dir.join("QUES.toml"), "QU06 = \"清算之日\"\n").expect("another table");

        let locale = Locale::read_dir(&dir).expect("a locale");

        assert_eq!(locale.index(b"GMTX", 5), Some(" (%d of %d hp, %d 金币)\n"));
        assert_eq!(locale.index(b"GMTX", 10), Some("已征募：%s"));
        assert_eq!(locale.key(b"QUES", FourCc::new(b"QU06")), Some("清算之日"));
        assert_eq!(locale.index(b"GMTX", 11), None);
        assert_eq!(locale.key(b"QUES", FourCc::new(b"QU07")), None);
        assert_eq!(locale.len(), 3);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_last_file_wins_and_markup_is_kept() {
        let mut locale = Locale::default();

        locale
            .add_file(FourCc::new(b"GMTX"), "0 = \"first\"\n")
            .expect("a first value");
        locale
            .add_file(FourCc::new(b"GMTX"), "0 = \"\\u0001FFDDAA彩色\\n第二行\"\n")
            .expect("a replacement");

        assert_eq!(locale.index(b"GMTX", 0), Some("\u{1}FFDDAA彩色\n第二行"));
    }

    #[test]
    fn malformed_tables_are_refused_with_their_name() {
        let dir = scratch("refused");
        std::fs::write(dir.join("GMTX.toml"), "0 = 12\n").expect("a bad value");
        let error = Locale::read_dir(&dir).expect_err("refused");
        assert!(error.contains("GMTX.toml"), "{error}");
        assert!(error.contains("not a string"), "{error}");

        std::fs::write(dir.join("GMTX.toml"), "noindex = \"text\"\n").expect("a bad key");
        let error = Locale::read_dir(&dir).expect_err("refused");
        assert!(error.contains("neither a decimal index"), "{error}");

        std::fs::write(dir.join("BAD.toml"), "0 = \"text\"\n").expect("a bad table id");
        let error = Locale::read_dir(&dir).expect_err("refused");
        assert!(error.contains("BAD.toml"), "{error}");

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_toml_files_in_the_directory_are_read() {
        let dir = scratch("only-toml");
        std::fs::write(dir.join("GMTX.toml"), "0 = \"中文\"\n").expect("a table");
        std::fs::write(dir.join("README.txt"), "not a table").expect("another file");

        let locale = Locale::read_dir(&dir).expect("a locale");
        assert_eq!(locale.index(b"GMTX", 0), Some("中文"));
        assert_eq!(locale.len(), 1);

        let _ = std::fs::remove_dir_all(dir);
    }

    /// Archive folders group their tables, and expansion archives load
    /// after the base game's whatever their names sort like.
    #[test]
    fn archive_folders_are_read_base_then_expansion() {
        let dir = scratch("archive-folders");
        std::fs::create_dir_all(dir.join("textdata.cam")).expect("a base archive");
        std::fs::create_dir_all(dir.join("mx_gpltext.cam")).expect("an expansion archive");
        std::fs::create_dir_all(dir.join("mx_textdata.cam")).expect("an expansion archive");
        std::fs::write(
            dir.join("textdata.cam/GMTX.toml"),
            "0 = \"基础\"\n1 = \"保留\"\n",
        )
        .expect("base text");
        std::fs::write(dir.join("mx_textdata.cam/GMTX.toml"), "0 = \"资料片\"\n")
            .expect("expansion text");
        std::fs::write(dir.join("mx_gpltext.cam/QUES.toml"), "QU06 = \"清算日\"\n")
            .expect("a keyed table");
        std::fs::create_dir_all(dir.join("openregent.cam")).expect("the interface folder");
        std::fs::write(
            dir.join("openregent.cam/ui.toml"),
            "\"Adjust Settings\" = \"调整设置\"\n",
        )
        .expect("interface text");

        let locale = Locale::read_dir(&dir).expect("a locale");

        assert_eq!(locale.index(b"GMTX", 0), Some("资料片"));
        assert_eq!(locale.index(b"GMTX", 1), Some("保留"));
        assert_eq!(locale.key(b"QUES", FourCc::new(b"QU06")), Some("清算日"));
        assert_eq!(locale.ui("Adjust Settings"), Some("调整设置"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_ui_file_replaces_whole_interface_strings() {
        let mut locale = Locale::default();
        locale
            .add_ui_file("\"MAIN MENU\" = \"主菜单\"\n\"BOOK OF LORE\" = \"知识之书\"\n")
            .expect("ui text");

        assert_eq!(locale.ui("MAIN MENU"), Some("主菜单"));
        assert_eq!(locale.ui("BOOK OF LORE"), Some("知识之书"));
        assert_eq!(locale.ui("MENU"), None);
    }

    #[test]
    fn a_quest_file_replaces_goals_and_backgrounds_separately() {
        let mut locale = Locale::default();
        locale
            .add_quest_file(
                "\"QU01.short\" = \"建设一座竞技场。\"\n\"QU01.long\" = \"不要灰心，陛下。\"\n",
            )
            .expect("quest briefs");

        assert_eq!(locale.brief("QU01", false), Some("建设一座竞技场。"));
        assert_eq!(locale.brief("QU01", true), Some("不要灰心，陛下。"));
        assert_eq!(locale.brief("QU02", false), None);
        assert!(locale.add_quest_file("\"QU01.title\" = \"x\"").is_err());
    }
}
