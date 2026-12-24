//! Where the user's external text and font are, in `config.toml`.
//!
//! ```toml
//! [localization]
//! language = "zh_CN"
//! directory = "D:/openregent/locales/zh_CN"
//! font = "D:/openregent/fonts/NotoSansSC-Regular.ttf"
//! ```
//!
//! `language` chooses the locale; with `directory` omitted, the text is
//! in `locales/<language>` beside the config file. `font` is optional.
//! Both paths are relative to the config file unless absolute or `~/`.
//! An absent section, or an empty `language`, leaves the game as it was.

use std::path::{Path, PathBuf};

use toml::{Table, Value};

use super::config;

/// The config section holding the external locale.
pub const SECTION: &str = "localization";

/// What `[localization]` selects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// The language id, as `zh_CN`.
    pub language: String,
    /// The directory of `<table>.toml` translation files.
    pub directory: PathBuf,
    /// An optional font file, replacing the built-in primary face.
    pub font: Option<PathBuf>,
}

/// The choice in the file at `path`; `None` when there is none, or
/// `language` is empty.
///
/// # Errors
///
/// A file that will not read or is not TOML, a wrong value type, a
/// language unusable as a directory name, or a directory that does not
/// exist or is not a directory.
pub fn load_at(path: &Path) -> Result<Option<Choice>, String> {
    let shown = |message: String| format!("{}: {message}", path.display());
    let text = match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(shown(e.to_string())),
        Ok(text) => text,
    };
    let file: Table = toml::from_str(&text).map_err(|e| shown(e.to_string()))?;
    let Some(section) = file.get(SECTION) else {
        return Ok(None);
    };
    let Value::Table(section) = section else {
        return Err(shown(format!("[{SECTION}] is not a table")));
    };
    let Some(language) = section.get("language") else {
        return Ok(None);
    };
    let Value::String(language) = language else {
        return Err(shown(format!("[{SECTION}] language is not a string")));
    };

    if language.is_empty() {
        return Ok(None);
    }

    let base = path.parent().unwrap_or(Path::new(""));
    let default_dir = || {
        if language
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        {
            Ok(base.join("locales").join(language))
        } else {
            Err(shown(format!(
                "[{SECTION}] language {language:?} cannot name a directory; set directory explicitly"
            )))
        }
    };
    let directory = match section.get("directory") {
        Some(Value::String(value)) if !value.is_empty() => config::expanded(base, value),
        None | Some(Value::String(_)) => default_dir()?,
        Some(other) => {
            return Err(shown(format!(
                "[{SECTION}] directory = {other} is not a path"
            )));
        }
    };
    let font = match section.get("font") {
        Some(Value::String(value)) if !value.is_empty() => Some(config::expanded(base, value)),
        None | Some(Value::String(_)) => None,
        Some(other) => {
            return Err(shown(format!(
                "[{SECTION}] font = {other} is not a path"
            )));
        }
    };

    if !directory.is_dir() {
        return Err(shown(format!(
            "localization directory {} does not exist or is not a directory",
            directory.display()
        )));
    }

    Ok(Some(Choice {
        language: language.clone(),
        directory,
        font,
    }))
}

/// [`load_at`] of the user's `config.toml`.
///
/// # Errors
///
/// As [`load_at`].
pub fn load() -> Result<Option<Choice>, String> {
    config::path().map_or(Ok(None), |path| load_at(&path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdata::scratch;

    #[test]
    fn no_section_or_empty_language_keeps_the_builtin_text() {
        let dir = scratch("localization-none");
        let at = dir.path().join("config.toml");
        std::fs::write(&at, "").expect("a config");
        assert_eq!(load_at(&at), Ok(None));
        std::fs::write(&at, "[localization]\nlanguage = \"\"\n").expect("a config");
        assert_eq!(load_at(&at), Ok(None));
    }

    #[test]
    fn a_language_uses_its_sibling_directory_and_resolves_paths() {
        let dir = scratch("localization-choice");
        let locale = dir.path().join("locales").join("zh_CN");
        std::fs::create_dir_all(&locale).expect("a locale folder");
        let at = dir.path().join("config.toml");
        std::fs::write(&at, "[localization]\nlanguage = \"zh_CN\"\n").expect("a config");

        assert_eq!(
            load_at(&at),
            Ok(Some(Choice {
                language: "zh_CN".to_owned(),
                directory: locale,
                font: None,
            }))
        );

        std::fs::write(
            &at,
            "[localization]\nlanguage = \"zh_CN\"\ndirectory = \"custom\"\nfont = \"fonts/cjk.ttf\"\n",
        )
        .expect("a config");
        std::fs::create_dir(dir.path().join("custom")).expect("a custom folder");

        assert_eq!(
            load_at(&at),
            Ok(Some(Choice {
                language: "zh_CN".to_owned(),
                directory: dir.path().join("custom"),
                font: Some(dir.path().join("fonts").join("cjk.ttf")),
            }))
        );
    }

    #[test]
    fn a_missing_selected_directory_is_an_error() {
        let dir = scratch("localization-missing");
        let at = dir.path().join("config.toml");
        std::fs::write(&at, "[localization]\nlanguage = \"zh_CN\"\n").expect("a config");
        let error = load_at(&at).expect_err("missing locale");

        assert!(error.contains("does not exist"), "{error}");
        assert!(error.contains("zh_CN"), "{error}");
    }

    #[test]
    fn an_external_directory_need_not_be_named_by_the_language() {
        let dir = scratch("localization-external");
        let locale = dir.path().join("somewhere").join("中文");
        std::fs::create_dir_all(&locale).expect("a locale folder");
        let at = dir.path().join("config.toml");
        std::fs::write(
            &at,
            "[localization]\nlanguage = \"zh_CN\"\ndirectory = \"somewhere/中文\"\n",
        )
        .expect("a config");

        let choice = load_at(&at).expect("a choice").expect("selected");
        assert_eq!(choice.directory, locale);
    }
}
