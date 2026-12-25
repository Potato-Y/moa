use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use super::{built_in, dark, light, parse, parse::to_ghostty};
use crate::{model::Theme, theme::ImportError};

const MAX_FILE_SIZE: u64 = 1024 * 1024;
const EXTENSIONS: [&str; 4] = [".itermcolors", ".txt", ".xml", ".conf"];

/// The built-in themes and the imported ones, which are files named after the theme.
pub struct ThemeStore {
    dir: PathBuf,
}

impl ThemeStore {
    /// `dir` is the settings folder. Themes go into its `themes` folder.
    pub fn open(dir: &Path) -> Self {
        Self { dir: dir.into() }
    }

    /// Built-in themes first, then imported ones by name.
    pub fn list(&self) -> Vec<Theme> {
        let mut imported: Vec<Theme> = fs::read_dir(self.dir.join("themes"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| self.imported(entry.file_name().to_str()?))
            .collect();
        imported.sort_by_key(|theme| theme.name.to_lowercase());
        let mut themes = vec![dark(), light()];
        themes.append(&mut imported);
        themes
    }

    pub fn get(&self, name: &str) -> Option<Theme> {
        built_in(name).or_else(|| self.imported(name))
    }

    /// Replaces an imported theme of the same name.
    pub fn import(&self, source: &Path) -> Result<Theme, ImportError> {
        let name = theme_name(&source.file_name().unwrap_or_default().to_string_lossy());
        let theme = read(source, &name)?;
        let path = self.dir.join("themes").join(&name);
        replace_file(&self.dir, &path, &to_ghostty(&theme)).map_err(ImportError::Save)?;
        Ok(theme)
    }

    pub fn remove(&self, name: &str) -> io::Result<()> {
        fs::remove_file(self.path(name).ok_or(io::ErrorKind::NotFound)?)
    }

    fn imported(&self, name: &str) -> Option<Theme> {
        read(&self.path(name)?, name).ok()
    }

    /// `None` for a name `import` never gives out. The settings file is edited by hand, so the
    /// name may be a path or a device.
    fn path(&self, name: &str) -> Option<PathBuf> {
        (safe_name(name) == name).then(|| self.dir.join("themes").join(name))
    }
}

fn read(path: &Path, name: &str) -> Result<Theme, ImportError> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_FILE_SIZE + 1).read_to_end(&mut bytes))
        .map_err(ImportError::Read)?;
    if bytes.len() as u64 > MAX_FILE_SIZE {
        return Err(ImportError::TooLarge);
    }
    parse(name, &bytes)
}

fn theme_name(file_name: &str) -> String {
    let mut name = file_name;
    // Browsers add their own extension, as in `Name.itermcolors.txt`.
    while let Some(stem) = EXTENSIONS.iter().find_map(|extension| {
        let (stem, end) = name.split_at_checked(name.len().checked_sub(extension.len())?)?;
        end.eq_ignore_ascii_case(extension).then_some(stem)
    }) {
        name = stem;
    }
    safe_name(name)
}

/// Turns any text into a file name Windows accepts and no built-in theme has.
fn safe_name(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let name = name
        .trim_start()
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    if name.is_empty() {
        return "theme".into();
    }
    // Windows reserves device names with any extension.
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_uppercase();
    let numbered = |device| {
        stem.strip_prefix(device).is_some_and(|n| {
            matches!(
                n,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    };
    if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
        || numbered("COM")
        || numbered("LPT")
    {
        return format!("_{name}");
    }
    if built_in(name).is_some() {
        return format!("{name} 2");
    }
    name.into()
}

/// Writes next to the target and swaps it in, so a crash never leaves half a file. `temp_dir`
/// must be on the same drive.
pub(crate) fn replace_file(temp_dir: &Path, path: &Path, text: &str) -> io::Result<()> {
    fs::create_dir_all(temp_dir)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp = temp_dir.join(format!("moa-{}.tmp", std::process::id()));
    let result = File::create(&temp)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        // The first error is the one to report.
        let _ = fs::remove_file(&temp);
    }
    result
}
