//! Export: a folder and a `.zip` with the executable and the project, to give to another person.
//! Only for the system where it runs (the executable is copied as it is).

use renrs::project::MANIFEST;
use renrs::Project;
use std::fs;
use std::path::{Path, PathBuf};

/// Mark that tells a previous export (can be replaced) from a user folder.
const MARK: &str = ".renrs-export";

#[derive(Debug)]
pub struct Exported {
    pub folder: PathBuf,
    pub zip: PathBuf,
    pub files: usize,
    pub warnings: Vec<String>,
}

fn clean(s: &str) -> String {
    let s: String = s.trim().chars().map(|c| if c.is_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect();
    s.trim_matches(|c| c == '_' || c == '.').to_string()
}

fn err(what: &str, path: &Path, e: std::io::Error) -> String {
    format!("could not {what} '{}': {e}", path.display())
}

/// Real path of something that may not exist yet.
fn resolve(path: &Path) -> PathBuf {
    let full = std::env::current_dir().map(|c| c.join(path)).unwrap_or_else(|_| path.to_path_buf());
    for base in full.ancestors() {
        if let Ok(real) = fs::canonicalize(base) {
            return real.join(full.strip_prefix(base).unwrap_or(Path::new("")));
        }
    }
    full
}

/// A link is only accepted if it is a file already inside `game/`: if not, what is
/// outside (maybe private) would end up in the game you share.
fn check_link(path: &Path, game: &Path) -> Result<(), String> {
    let inside = fs::canonicalize(path).is_ok_and(|t| t.is_file() && t.starts_with(game));
    if inside {
        return Ok(());
    }
    Err(format!("'{}' is a link that does not go to a file in game/: replace it with a copy", path.display()))
}

/// Files of `game/`, without saves, screenshots or hidden ones. `game` is its real path.
fn collect(dir: &Path, game: &Path, out: &mut Vec<PathBuf>, top: bool) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| err("leer", dir, e))? {
        let entry = entry.map_err(|e| err("leer", dir, e))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || (top && is_player_data(&name)) {
            continue;
        }
        let path = entry.path();
        let kind = entry.file_type().map_err(|e| err("leer", &path, e))?;
        if kind.is_symlink() {
            check_link(&path, game)?;
        }
        if kind.is_dir() {
            collect(&path, game, out, false)?;
        } else if path.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

fn is_player_data(name: &str) -> bool {
    name == "saves" || name == "screenshots"
}

fn remove(path: &Path) -> Result<(), String> {
    let result = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    result.map_err(|e| err("reemplazar", path, e))
}

/// Deletes the previous export except the saves and screenshots inside.
fn clear_previous(folder: &Path) -> Result<(), String> {
    for entry in fs::read_dir(folder).map_err(|e| err("leer", folder, e))?.flatten() {
        // A `game` that is a link is removed without entering: its content is not from the export.
        if entry.file_name() != "game" || entry.file_type().is_ok_and(|t| t.is_symlink()) {
            remove(&entry.path())?;
            continue;
        }
        for inner in fs::read_dir(entry.path()).map_err(|e| err("leer", folder, e))?.flatten() {
            if !is_player_data(&inner.file_name().to_string_lossy()) {
                remove(&inner.path())?;
            }
        }
    }
    Ok(())
}

pub fn export(project: &Path, dest: &Path, exe: &Path) -> Result<Exported, String> {
    if project.is_file() {
        return Err("To export, open the project folder and not a single .rpy".into());
    }
    let p = Project::open(project).map_err(|e| e.to_string())?;
    let mut warnings = p.check().map_err(|errors| format!("The project has errors: {}", errors.join(" · ")))?;

    warnings.extend(crate::theme::project_warnings(&p));
    let mut slug = clean(&p.name);
    // `game` would clash with the resources folder.
    if slug.is_empty() || slug.eq_ignore_ascii_case("game") {
        slug = "juego".into();
    }
    let name = format!("{slug}-{}-{}", clean(&p.version), std::env::consts::OS);
    let folder = dest.join(&name);
    let zip = dest.join(format!("{name}.zip"));
    if resolve(&folder).starts_with(resolve(&p.game)) {
        return Err("The destination cannot be inside game/".into());
    }

    // Exporting over the project itself would empty it before copying.
    let real_folder = resolve(&folder);
    if resolve(&p.root).starts_with(&real_folder) || resolve(&p.game).starts_with(&real_folder) {
        return Err(format!(
            "'{}' contains the project that you are exporting: choose another destination",
            folder.display()
        ));
    }
    let game = resolve(&p.game);
    if !game.starts_with(resolve(&p.root)) {
        return Err("game/ is a link to a folder outside the project: it cannot be exported".into());
    }
    if fs::symlink_metadata(p.root.join(MANIFEST)).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(format!("{MANIFEST} is a link: replace it with a copy"));
    }

    let mut sources = Vec::new();
    collect(&p.game, &game, &mut sources, true)?;
    sources.sort();

    if folder.exists() {
        if !folder.join(MARK).is_file() {
            return Err(format!("'{}' already exists and is not a previous export", folder.display()));
        }
        clear_previous(&folder)?;
    }
    fs::create_dir_all(folder.join("game")).map_err(|e| err("crear", &folder, e))?;
    let write = |rel: &str, data: &[u8]| {
        let path = folder.join(rel);
        fs::write(&path, data).map_err(|e| err("escribir", &path, e))
    };
    write(MARK, b"Made by renrs: when you export again, this folder is replaced.\n")?;

    // (path inside the folder, is executable)
    let mut files: Vec<(PathBuf, bool)> = Vec::new();
    let manifest = fs::read_to_string(p.root.join(MANIFEST))
        .unwrap_or_else(|_| format!("nombre = \"{slug}\"\nversion = \"{}\"\n", clean(&p.version)));
    // The shared game saves in the player's data folder.
    let manifest: String = manifest
        .lines()
        .filter(|l| l.split('=').next().is_some_and(|k| k.trim() != "guardado"))
        .map(|l| format!("{l}\n"))
        .chain(["guardado = \"usuario\"\n".to_string()])
        .collect();
    write(MANIFEST, manifest.as_bytes())?;
    files.push((MANIFEST.into(), false));
    write("LICENSE_DEJAVU.txt", include_bytes!("../assets/LICENSE_DEJAVU"))?;
    files.push(("LICENSE_DEJAVU.txt".into(), false));

    let program = format!("{slug}{}", std::env::consts::EXE_SUFFIX);
    fs::copy(exe, folder.join(&program)).map_err(|e| err("copy the executable", exe, e))?;
    files.push((program.into(), true));

    let mut has_audio = false;
    for source in &sources {
        let rel = Path::new("game").join(source.strip_prefix(&p.game).unwrap_or(source));
        let target = folder.join(&rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| err("crear", parent, e))?;
        }
        fs::copy(source, &target).map_err(|e| err("copiar", source, e))?;
        has_audio |= source.extension().is_some_and(|x| ["ogg", "wav"].iter().any(|a| x.eq_ignore_ascii_case(a)));
        files.push((rel, false));
    }

    write_zip(&zip, &folder, &name, &files).map_err(|e| err("create the zip", &zip, e))?;

    if has_audio && !cfg!(feature = "audio") {
        warnings.push(
            "This executable was compiled without audio: compile again with --features audio and export again".into(),
        );
    }
    if cfg!(debug_assertions) {
        warnings.push("Debug executable (slow and big): export from a --release build".into());
    }
    Ok(Exported { folder, zip, files: files.len(), warnings })
}

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        *slot = (0..8).fold(i as u32, |c, _| if c & 1 == 1 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 });
    }
    !data.iter().fold(!0u32, |c, b| table[((c ^ *b as u32) & 0xff) as usize] ^ (c >> 8))
}

/// Zip without compression (images and audio are already compressed). Keeps run permission.
fn write_zip(zip: &Path, folder: &Path, prefix: &str, files: &[(PathBuf, bool)]) -> std::io::Result<()> {
    use std::io::{Error, Write};
    let too_big = || Error::other("the game is over the limit of the zip format (4 GB or 65535 files)");
    let mut out = std::io::BufWriter::new(fs::File::create(zip)?);
    let mut central = Vec::new();
    let mut offset: u64 = 0;
    for (rel, executable) in files {
        let data = fs::read(folder.join(rel))?;
        let name = format!("{prefix}/{}", rel.to_string_lossy().replace('\\', "/"));
        let size = u32::try_from(data.len()).map_err(|_| too_big())?;
        let start = u32::try_from(offset).map_err(|_| too_big())?;
        // Common fields: version, UTF-8 name, no compression, date 1980-01-01, CRC and sizes.
        let mut common = Vec::new();
        for v in [20u16, 0x0800, 0, 0, 0x21] {
            common.extend(v.to_le_bytes());
        }
        for v in [crc32(&data), size, size] {
            common.extend(v.to_le_bytes());
        }
        common.extend((name.len() as u16).to_le_bytes());
        common.extend(0u16.to_le_bytes());

        out.write_all(&0x0403_4b50u32.to_le_bytes())?;
        out.write_all(&common)?;
        out.write_all(name.as_bytes())?;
        out.write_all(&data)?;
        offset += 30 + name.len() as u64 + u64::from(size);

        central.extend(0x0201_4b50u32.to_le_bytes());
        central.extend(0x0314u16.to_le_bytes()); // creado en Unix: guarda permisos
        central.extend(&common);
        central.extend([0u8; 6]); // comentario, disco, atributos internos
        let mode: u32 = if *executable { 0o100755 } else { 0o100644 };
        central.extend((mode << 16).to_le_bytes());
        central.extend(start.to_le_bytes());
        central.extend(name.as_bytes());
    }
    let count = u16::try_from(files.len()).map_err(|_| too_big())?;
    let start = u32::try_from(offset).map_err(|_| too_big())?;
    out.write_all(&central)?;
    out.write_all(&0x0605_4b50u32.to_le_bytes())?;
    out.write_all(&[0u8; 4])?;
    out.write_all(&count.to_le_bytes())?;
    out.write_all(&count.to_le_bytes())?;
    out.write_all(&(central.len() as u32).to_le_bytes())?;
    out.write_all(&start.to_le_bytes())?;
    out.write_all(&[0u8; 2])?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_crc() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn exports_without_saves_and_keeps_other_folders() {
        let d = std::env::temp_dir().join(format!("renrs-export-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let proj = d.join("p");
        Project::create(&proj, "Mi juego").unwrap();
        fs::create_dir_all(proj.join("game/saves")).unwrap();
        fs::write(proj.join("game/saves/quick.sav"), "x").unwrap();
        let exe = d.join("exe");
        fs::write(&exe, "binario").unwrap();

        let x = export(&proj, &d.join("out"), &exe).unwrap();
        assert!(x.folder.join(format!("Mi_juego{}", std::env::consts::EXE_SUFFIX)).is_file());
        assert!(x.folder.join("game/script.rpy").is_file());
        assert!(!x.folder.join("game/saves").exists());
        assert!(fs::read(&x.zip).unwrap().starts_with(b"PK\x03\x04"));
        export(&proj, &d.join("out"), &exe).unwrap(); // replaces the previous one

        // Games saved in the exported folder survive; `saves` subfolders are copied.
        fs::create_dir_all(x.folder.join("game/saves")).unwrap();
        fs::write(x.folder.join("game/saves/quick.sav"), "mia").unwrap();
        fs::create_dir_all(proj.join("game/images/saves")).unwrap();
        fs::write(proj.join("game/images/saves/fondo.png"), "img").unwrap();
        export(&proj, &d.join("out"), &exe).unwrap();
        assert_eq!(fs::read_to_string(x.folder.join("game/saves/quick.sav")).unwrap(), "mia");
        assert!(x.folder.join("game/images/saves/fondo.png").is_file());
        assert!(fs::read_to_string(x.folder.join(MANIFEST)).unwrap().contains("guardado = \"usuario\""));
        assert_eq!(Project::open(&proj).unwrap().data_dir(), proj.join("game"));
        assert!(!Project::open(&x.folder).unwrap().data_dir().starts_with(&x.folder));

        fs::remove_file(x.folder.join(MARK)).unwrap();
        assert!(export(&proj, &d.join("out"), &exe).unwrap_err().contains("already exists"));
        assert!(export(&proj, &proj.join("game/dentro"), &exe).unwrap_err().contains("game/"));
        assert!(!proj.join("game/dentro").exists());
        fs::write(proj.join("game/script.rpy"), "label start:\n    voz alta\n").unwrap();
        assert!(export(&proj, &d.join("otro"), &exe).unwrap_err().contains("errors"));
        fs::remove_dir_all(d).unwrap();
    }
}

#[cfg(test)]
mod proteccion_tests {
    use super::*;

    fn setup(name: &str) -> (PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("renrs-prot-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let src = base.join("src");
        Project::create(&src, "p").unwrap();
        (base, src)
    }

    #[test]
    fn export_over_itself_deletes_nothing() {
        let (base, src) = setup("propio");
        let exe = std::env::current_exe().unwrap();
        let first = export(&src, &base.join("out"), &exe).unwrap().folder;
        let script = first.join("game/script.rpy");
        let before = fs::read(&script).unwrap();
        let error = export(&first, &base.join("out"), &exe).unwrap_err();
        assert!(error.contains("contains the project"), "{error}");
        assert_eq!(fs::read(&script).unwrap(), before);
        // To another place it is allowed.
        export(&first, &base.join("otro"), &exe).unwrap();
        fs::remove_dir_all(base).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn outside_links_are_not_exported() {
        use std::os::unix::fs::symlink;
        let (base, src) = setup("enlace");
        let exe = std::env::current_exe().unwrap();
        fs::write(base.join("privado.txt"), "CLAVE").unwrap();
        let link = src.join("game/nota.txt");
        symlink(base.join("privado.txt"), &link).unwrap();
        assert!(export(&src, &base.join("out"), &exe).unwrap_err().contains("enlace"));
        fs::remove_file(&link).unwrap();
        symlink(src.join("game/script.rpy"), src.join("game/copia.txt")).unwrap();
        export(&src, &base.join("out"), &exe).unwrap();
        fs::remove_dir_all(base).unwrap();
    }
}
