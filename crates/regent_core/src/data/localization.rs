//! External UTF-8 text, laid over the game's own `STRT` tables.
//!
//! A directory holds one TOML file per table, its name the table's four
//! characters (`GMTX.toml`, `QUES.toml`). A top-level key is either a
//! decimal index (`5`) or a four-character key (`QU06`, `h001`); the value
//! is the replacement string. Files are read in name order, so a later
//! value replaces an earlier one.
//!
//! ```text
//! # GMTX.toml
//! 5 = " (%d of %d hp, %d 金币)"
//! 10 = "已征募：%s"
//!
//! # QUES.toml
//! QU06 = "清算之日"
//! ```
//!
//! The text is UTF-8 and may use TOML escapes and multiline strings.
//! Existing markup is kept as it was: `\u0001RRGGBB`, line breaks, and
//! `%s` / `%d` conversions. The original tables are not changed.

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
}

impl Locale {
    /// Read every `*.toml` file directly in `directory`.
    ///
    /// # Errors
    ///
    /// If the directory will not read, a file will not read or is not
    /// valid UTF-8 TOML, its file name is not a table id, or an entry is
    /// not a string or has neither a decimal index nor a four-character
    /// key.
    pub fn read_dir(directory: &Path) -> Result<Locale, String> {
        let mut paths: Vec<_> = std::fs::read_dir(directory)
            .map_err(|e| format!("{}: {e}", directory.display()))?
            .filter_map(|entry| {
                let path = entry.ok()?.path();

                (path.is_file()
                    && path
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("toml")))
                .then_some(path)
            })
            .collect();

        paths.sort();

        let mut locale = Locale::default();

        for path in paths {
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or_else(|| format!("{}: the table id is not UTF-8", path.display()))?;
            let table = FourCc::new(
                &stem
                    .as_bytes()
                    .try_into()
                    .map_err(|_| format!("{}: the table id is not four ASCII bytes", path.display()))?,
            );
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("{}: {e}", path.display()))?;

            locale.add_file(table, &text).map_err(|e| format!("{}: {e}", path.display()))?;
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
                Err(_) if key.len() == 4 && key.is_ascii() => {
                    Entry::Key(FourCc::new(key.as_bytes().try_into().map_err(|_| {
                        format!("entry key {key:?} is not four bytes")
                    })?))
                }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "openregent-locale-{name}-{}",
            std::process::id()
        ));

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
        std::fs::write(dir.join("QUES.toml"), "QU06 = \"清算之日\"\n")
            .expect("another table");

        let locale = Locale::read_dir(&dir).expect("a locale");

        assert_eq!(
            locale.index(b"GMTX", 5),
            Some(" (%d of %d hp, %d 金币)\n")
        );
        assert_eq!(locale.index(b"GMTX", 10), Some("已征募：%s"));
        assert_eq!(
            locale.key(b"QUES", FourCc::new(b"QU06")),
            Some("清算之日")
        );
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
            .add_file(
                FourCc::new(b"GMTX"),
                "0 = \"\\u0001FFDDAA彩色\\n第二行\"\n",
            )
            .expect("a replacement");

        assert_eq!(
            locale.index(b"GMTX", 0),
            Some("\u{1}FFDDAA彩色\n第二行")
        );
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
}
