//! Projects: a folder with `proyecto.toml` and `game/` with one or more `.rpy`.

use crate::error::{EngineError, Result};
use crate::expr::{split_flags, split_interp, Piece};
use crate::parser::parse_script_at;
use crate::richtext;
use crate::save::{escape, unescape};
use crate::vm::Engine;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// File, inside `saves/`, with the `persistent.*` variables.
pub const PERSISTENT_FILE: &str = "persistente.txt";

pub const MANIFEST: &str = "proyecto.toml";

/// A script file: name relative to `game/` and content.
#[derive(Debug, Clone)]
pub struct Source {
    pub name: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Project {
    pub root: PathBuf,
    /// Folder of scripts, images, audio and saves.
    pub game: PathBuf,
    pub name: String,
    pub version: String,
    /// If a single `.rpy` was opened, only that one is loaded.
    single: Option<PathBuf>,
}

fn io_err(what: &str, path: &Path, e: std::io::Error) -> EngineError {
    EngineError::new(format!("could not {what} '{}': {e}", path.display()))
}

fn parent_or_dot(p: &Path) -> PathBuf {
    match p.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// For a single `.rpy` in `dir`: if it is inside the `game/` of a project, returns the project
/// folders (manifest and images); if not, `dir` for both.
fn project_dirs(dir: &Path) -> (PathBuf, PathBuf) {
    let full = std::env::current_dir().map(|c| c.join(dir)).unwrap_or_else(|_| dir.to_path_buf());
    for a in full.ancestors() {
        if a.file_name().is_some_and(|n| n == "game") && parent_or_dot(a).join(MANIFEST).is_file() {
            return (parent_or_dot(a), a.to_path_buf());
        }
    }
    (dir.to_path_buf(), dir.to_path_buf())
}

/// Limits so we do not walk half the disk if a wrong folder is opened.
const MAX_DEPTH: usize = 8;
const MAX_ENTRIES: usize = 20_000;

fn find_rpy(dir: &Path, out: &mut Vec<PathBuf>, depth: usize, seen: &mut usize) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(|e| io_err("leer", dir, e))? {
        let entry = entry.map_err(|e| io_err("leer", dir, e))?;
        *seen += 1;
        if *seen > MAX_ENTRIES {
            return Err(EngineError::new("the folder has too many files to be a project"));
        }
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        // `saves` and `screenshots` belong to the player only at the root of `game/`.
        if name.starts_with('.') || (depth == 0 && (name == "saves" || name == "screenshots")) {
            continue;
        }
        // `file_type` does not follow symbolic links to folders: there are no cycles.
        if entry.file_type().map_err(|e| io_err("leer", &path, e))?.is_dir() {
            if depth < MAX_DEPTH {
                find_rpy(&path, out, depth + 1, seen)?;
            }
        } else if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("rpy")) {
            out.push(path);
        }
    }
    Ok(())
}

/// Reads `key = "value"` from the manifest. Unknown keys are ignored.
fn manifest_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        if k.trim_start_matches('\u{feff}').trim() != key {
            return None;
        }
        let v = v.trim().strip_prefix('"')?;
        v.split_once('"').map(|(v, _)| v.to_string())
    })
}

/// Themes that a new project can use. The first one is the default look.
pub const THEMES: [&str; 3] = ["night", "light", "pink"];

/// `game/gui.rpy` of each theme: text, name, title, box, opacity, name box, button,
/// opacity, highlighted button, border, button text and menu background.
fn theme_file(theme: &str) -> Option<String> {
    let v: [&str; 12] = match theme {
        "night" => [
            "#ffffff", "#ffffff", "#ffffff", "#000000", "0.86", "#000000", "#000000", "0.8", "#1f458c", "#b3d9ff",
            "#ffffff", "#12172b",
        ],
        "light" => [
            "#222222", "#ffffff", "#222222", "#fbf7ef", "0.93", "#3b3b4f", "#fbf7ef", "0.95", "#ffd98a", "#8a6d3b",
            "#222222", "#e9e2d3",
        ],
        "pink" => [
            "#ffffff", "#ffd6e7", "#ffffff", "#3a1030", "0.82", "#8a2a63", "#4a1840", "0.88", "#c2417f", "#ff8fc0",
            "#ffffff", "#2b0c26",
        ],
        _ => return None,
    };
    let names = [
        "text_color",
        "name_color",
        "title_color",
        "textbox_color",
        "textbox_opacity",
        "namebox_color",
        "button_color",
        "button_opacity",
        "hover_color",
        "accent_color",
        "button_text_color",
        "background_color",
    ];
    let mut out = format!("# Game interface ('{theme}' theme). Change a value, save and press F5.\n\n");
    for (name, value) in names.iter().zip(v) {
        let quoted = if value.starts_with('#') { format!("\"{value}\"") } else { value.to_string() };
        out.push_str(&format!("define gui.{name} = {quoted}\n"));
    }
    out.push_str("\n# Sizes (on a 1280x720 screen).\ndefine gui.textbox_height = 200\ndefine gui.text_size = 30\ndefine gui.name_size = 30\ndefine gui.namebox_opacity = 0.85\ndefine gui.corner_radius = 16\ndefine gui.shadow = 0.5\n\n# Your own images (remove the # and put your files in game/gui/).\n# define gui.textbox = \"gui/textbox.png\"\n# define gui.button = \"gui/button.png\"\n# define gui.button_hover = \"gui/button_hover.png\"\n");
    Some(out)
}

impl Project {
    /// Opens a project folder, a `game/` folder or a single `.rpy`.
    pub fn open(path: impl AsRef<Path>) -> Result<Project> {
        let path = path.as_ref();
        let mut single = None;
        let (root, game) = if path.is_file() {
            single = Some(path.to_path_buf());
            project_dirs(&parent_or_dot(path))
        } else if path.join("game").is_dir() {
            (path.to_path_buf(), path.join("game"))
        } else if path.is_dir() {
            let is_game = path.file_name().is_some_and(|n| n == "game");
            (if is_game { parent_or_dot(path) } else { path.to_path_buf() }, path.to_path_buf())
        } else {
            return Err(EngineError::new(format!("'{}' does not exist", path.display())));
        };
        let manifest = fs::read_to_string(root.join(MANIFEST)).unwrap_or_default();
        let folder = fs::canonicalize(&root)
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "proyecto".into());
        Ok(Project {
            name: manifest_value(&manifest, "nombre").unwrap_or(folder),
            version: manifest_value(&manifest, "version").unwrap_or_else(|| "0.1".into()),
            root,
            game,
            single,
        })
    }

    /// Where saves, settings and screenshots go. Exported games (`guardado = "usuario"`) use the
    /// user data folder, because there may be no write permission where they are installed.
    pub fn data_dir(&self) -> PathBuf {
        let manifest = fs::read_to_string(self.root.join(MANIFEST)).unwrap_or_default();
        if manifest_value(&manifest, "guardado").as_deref() != Some("usuario") {
            return self.game.clone();
        }
        let var = |v: &str| std::env::var_os(v).filter(|v| !v.is_empty()).map(PathBuf::from);
        let home = || var("HOME").or_else(|| var("USERPROFILE")).unwrap_or_else(|| PathBuf::from("."));
        let base = var("RENRS_DATA_DIR").unwrap_or_else(|| {
            let system = if cfg!(windows) {
                var("APPDATA")
            } else if cfg!(target_os = "macos") {
                Some(home().join("Library/Application Support"))
            } else {
                var("XDG_DATA_HOME")
            };
            system.unwrap_or_else(|| home().join(".local/share")).join("renrs")
        });
        let folder: String = self.name.chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).collect();
        base.join(folder)
    }

    /// Scripts in alphabetical order (the order in which `define` and `default` run).
    pub fn sources(&self) -> Result<Vec<Source>> {
        let mut files = Vec::new();
        match &self.single {
            Some(f) => files.push(f.clone()),
            None => find_rpy(&self.game, &mut files, 0, &mut 0)?,
        }
        files.sort();
        if files.is_empty() {
            return Err(EngineError::new(format!("there are no .rpy files in '{}'", self.game.display())));
        }
        files
            .iter()
            .map(|f| {
                let name = f.strip_prefix(&self.game).unwrap_or(f).to_string_lossy().replace('\\', "/");
                let text = fs::read_to_string(f).map_err(|e| io_err("leer", f, e))?;
                Ok(Source { name, text })
            })
            .collect()
    }

    /// Available languages: one `game/tl/<language>.tsv` file for each.
    pub fn languages(&self) -> Vec<String> {
        let mut out: Vec<String> = fs::read_dir(self.game.join("tl"))
            .map(|d| {
                d.flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().is_some_and(|x| x == "tsv"))
                    .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
                    .collect()
            })
            .unwrap_or_default();
        out.sort();
        out
    }

    /// The `original<TAB>translation` lines of a language (`\n` and `\t` escaped; `#` = comment).
    pub fn translation(&self, lang: &str) -> HashMap<String, String> {
        let text = fs::read_to_string(self.translation_path(lang)).unwrap_or_default();
        text.trim_start_matches('\u{feff}')
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| l.split_once('\t'))
            .map(|(a, b)| (unescape(a), unescape(b)))
            .collect()
    }

    fn translation_path(&self, lang: &str) -> PathBuf {
        self.game.join("tl").join(format!("{lang}.tsv"))
    }

    /// Translations that cannot be shown as they were written.
    pub fn translation_problems(&self, lang: &str) -> Vec<String> {
        let codes = |text: &str| -> Result<Vec<String>> {
            Ok(split_interp(text)?
                .into_iter()
                .filter_map(|p| match p {
                    Piece::Expr(src) => Some(split_flags(&src).0.trim().to_string()),
                    Piece::Lit(_) => None,
                })
                .collect())
        };
        let mut out = Vec::new();
        for (original, translation) in self.translation(lang) {
            if translation.is_empty() {
                continue;
            }
            let problem = match (codes(&original), codes(&translation)) {
                (_, Err(e)) => Some(e.msg),
                (Ok(known), Ok(used)) => used
                    .iter()
                    .find(|c| !known.contains(c))
                    .map(|c| format!("[{c}] is not in the original"))
                    .or_else(|| richtext::parse(&translation).err()),
                (Err(_), Ok(_)) => None,
            };
            if let Some(p) = problem {
                out.push(format!("tl/{lang}.tsv, \"{original}\": {p}"));
            }
        }
        out.sort();
        out
    }

    /// Creates or completes the template of a language without losing what is translated. Returns how many
    /// lines are still not translated.
    pub fn write_translation_template(&self, lang: &str) -> Result<usize> {
        if lang.is_empty() || !lang.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') {
            return Err(EngineError::new(format!("language name not valid: '{lang}'")));
        }
        let done = self.translation(lang);
        let path = self.translation_path(lang);
        let mut out = fs::read_to_string(&path).unwrap_or_else(|_| "# original<TAB>translation\n".to_string());
        if !out.ends_with('\n') {
            out.push('\n');
        }
        let mut missing = 0;
        for text in self.engine()?.translatable_texts() {
            if done.get(&text).map_or(true, |t| t.is_empty()) {
                missing += 1;
            }
            if !done.contains_key(&text) {
                let mut key = escape(&text);
                // Without the backslash, a text that starts with `#` would be read as a comment.
                if key.starts_with('#') {
                    key.insert(0, '\\');
                }
                out.push_str(&format!("{key}\t\n"));
            }
        }
        crate::save::write_atomic(&path, &out).map_err(|e| io_err("escribir", &path, e))?;
        Ok(missing)
    }

    pub fn engine(&self) -> Result<Engine> {
        Engine::from_sources(&self.sources()?)
    }

    /// Report for "Validate": the first syntax error of **each** file and, if all of them
    /// can be read, the error or warnings of the whole. `Ok` = it can be played (with warnings).
    pub fn check(&self) -> std::result::Result<Vec<String>, Vec<String>> {
        let sources = self.sources().map_err(|e| vec![e.to_string()])?;
        let errors: Vec<String> = sources
            .iter()
            .filter_map(|s| parse_script_at(&s.text, 0).err().map(|e| format!("{}, {e}", s.name)))
            .collect();
        if !errors.is_empty() {
            return Err(errors);
        }
        let engine = Engine::from_sources(&sources).map_err(|e| vec![e.to_string()])?;
        let mut warnings = engine.warnings().to_vec();
        warnings.extend(engine.missing_assets(&self.game));
        for lang in self.languages() {
            warnings.extend(self.translation_problems(&lang));
        }
        Ok(warnings)
    }

    /// Creates a new project that can be played at once. Does not write over a folder with content.
    pub fn create(dir: impl AsRef<Path>, name: &str) -> Result<Project> {
        Project::create_with_theme(dir, name, THEMES[0])
    }

    pub fn create_with_theme(dir: impl AsRef<Path>, name: &str, theme: &str) -> Result<Project> {
        // Old Spanish theme names are still accepted.
        let theme = match theme {
            "noche" => "night",
            "claro" => "light",
            "rosa" => "pink",
            other => other,
        };
        let dir = dir.as_ref();
        let gui = theme_file(theme)
            .ok_or_else(|| EngineError::new(format!("unknown theme '{theme}' (there are: {})", THEMES.join(", "))))?;
        // These characters would break the strings of the script or the manifest.
        let name: String = name.chars().filter(|c| !c.is_control() && !"\"\\[]{}".contains(*c)).collect();
        let name = name.trim();
        if name.is_empty() {
            return Err(EngineError::new("the project needs a name"));
        }
        if dir.exists() && fs::read_dir(dir).map_err(|e| io_err("leer", dir, e))?.next().is_some() {
            return Err(EngineError::new(format!("'{}' already exists and is not empty", dir.display())));
        }
        let game = dir.join("game");
        for sub in ["images", "audio", "gui"] {
            let d = game.join(sub);
            fs::create_dir_all(&d).map_err(|e| io_err("crear", &d, e))?;
        }
        let script = format!(
            "# {name}\n\ndefine config.name = \"{name}\"\ndefine e = Character(\"Eileen\", color=\"#c8ffc8\")\n\nimage bg start = \"#202840\"\n\nlabel start:\n    scene bg start with fade\n    e \"Hi! This project is new.\"\n    e \"Edit game/script.rpy and press F5 to see the changes.\"\n    return\n"
        );
        for (path, text) in [
            (dir.join(MANIFEST), format!("nombre = \"{name}\"\nversion = \"0.1\"\n")),
            (game.join("script.rpy"), script),
            (game.join("gui.rpy"), gui),
            (dir.join(".gitignore"), "game/saves/\ngame/screenshots/\n".to_string()),
        ] {
            fs::write(&path, text).map_err(|e| io_err("escribir", &path, e))?;
        }
        Project::open(dir)
    }
}
