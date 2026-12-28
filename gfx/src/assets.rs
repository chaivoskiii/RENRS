//! Image loading: turns the name the script uses (`bg cafeteria`, `eileen happy`)
//! into a file, a solid color or a "placeholder" if missing, and caches the textures.

use crate::color::{parse_hex, Rgb};
use macroquad::prelude::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub enum Art {
    Tex(Texture2D),
    Solid(Rgb),
    /// Not found (or could not be read): the renderer draws a placeholder with the name.
    Missing,
}

#[derive(Debug, PartialEq)]
pub enum Source {
    Solid(Rgb),
    File(PathBuf),
    /// What was searched, for the warning message.
    NotFound(String),
}

const EXTS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];

/// File names tried in `images/` for an undeclared image
/// (like Ren'Py: `bg cafeteria` → `bg cafeteria.png` or `bg_cafeteria.png`).
pub fn candidate_names(key: &str) -> Vec<String> {
    let variants = [key.to_string(), key.replace(' ', "_"), key.replace(' ', "-")];
    let mut out: Vec<String> = Vec::new();
    for v in variants {
        for ext in EXTS {
            let name = format!("{v}.{ext}");
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// Decides where image `key` comes from. `exists` is passed in to test it without a disk.
pub fn resolve(root: &Path, declared: &HashMap<String, String>, key: &str, exists: &dyn Fn(&Path) -> bool) -> Source {
    if let Some(src) = declared.get(key) {
        if let Some(rgb) = parse_hex(src) {
            return Source::Solid(rgb);
        }
        for base in [root.to_path_buf(), root.join("images")] {
            let p = base.join(src);
            if exists(&p) {
                return Source::File(p);
            }
        }
        return Source::NotFound(src.clone());
    }
    if key == "black" {
        return Source::Solid((0, 0, 0));
    }
    for name in candidate_names(key) {
        let p = root.join("images").join(name);
        if exists(&p) {
            return Source::File(p);
        }
    }
    Source::NotFound(format!("images/{key}.png"))
}

/// Decodes PNG, JPG or WebP (by content, not extension) to RGBA.
pub fn decode(bytes: &[u8]) -> Result<Image, String> {
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?.to_rgba8();
    let (w, h) = img.dimensions();
    let (Ok(width), Ok(height)) = (u16::try_from(w), u16::try_from(h)) else {
        return Err(format!("too big ({w}×{h})"));
    };
    Ok(Image { width, height, bytes: img.into_raw() })
}

pub struct Assets {
    root: PathBuf,
    declared: HashMap<String, String>,
    cache: HashMap<String, Art>,
    warned: HashSet<String>,
    warnings: Vec<String>,
}

impl Assets {
    pub fn new(root: PathBuf, declared: HashMap<String, String>) -> Assets {
        Assets { root, declared, cache: HashMap::new(), warned: HashSet::new(), warnings: Vec::new() }
    }

    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }

    /// Does the image exist? (no warning if missing).
    pub fn has(&self, key: &str) -> bool {
        !matches!(resolve(&self.root, &self.declared, key, &|p| p.is_file()), Source::NotFound(_))
    }

    pub fn get(&mut self, key: &str) -> &Art {
        if !self.cache.contains_key(key) {
            let art = self.load(key);
            self.cache.insert(key.to_string(), art);
        }
        &self.cache[key]
    }

    /// Image given by its path (the interface ones, `gui.textbox`…).
    pub fn get_file(&mut self, path: &str) -> &Art {
        let key = format!("gui:{path}");
        self.declared.entry(key.clone()).or_insert_with(|| path.to_string());
        self.get(&key)
    }

    fn warn_once(&mut self, key: &str, msg: String) {
        if self.warned.insert(key.to_string()) {
            self.warnings.push(msg);
        }
    }

    fn load(&mut self, key: &str) -> Art {
        match resolve(&self.root, &self.declared, key, &|p| p.is_file()) {
            Source::Solid(c) => Art::Solid(c),
            Source::NotFound(what) => {
                self.warn_once(key, format!("image '{key}' not found (searched {what}); a placeholder is drawn"));
                Art::Missing
            }
            Source::File(path) => {
                let bytes = match std::fs::read(&path) {
                    Ok(b) => b,
                    Err(e) => {
                        self.warn_once(key, format!("could not read '{}': {e}", path.display()));
                        return Art::Missing;
                    }
                };
                match decode(&bytes) {
                    Ok(img) => {
                        let tex = Texture2D::from_image(&img);
                        tex.set_filter(FilterMode::Linear);
                        Art::Tex(tex)
                    }
                    Err(e) => {
                        self.warn_once(key, format!("image '{}' not valid: {e}", path.display()));
                        Art::Missing
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decl(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn candidates_include_underscore_and_extensions() {
        let c = candidate_names("bg cafeteria");
        assert!(c.contains(&"bg cafeteria.png".to_string()));
        assert!(c.contains(&"bg_cafeteria.jpg".to_string()));
        assert!(c.contains(&"bg-cafeteria.webp".to_string()));
        let mut d = c.clone();
        d.sort();
        d.dedup();
        assert_eq!(c.len(), d.len(), "sin duplicados");
        // A name without spaces does not repeat variants.
        assert_eq!(candidate_names("black").len(), 4);
    }

    #[test]
    fn image_declared_as_color() {
        let r = resolve(Path::new("game"), &decl(&[("bg sala", "#202040")]), "bg sala", &|_| false);
        assert_eq!(r, Source::Solid((0x20, 0x20, 0x40)));
    }

    #[test]
    fn declared_image_searched_in_root_and_images() {
        let d = decl(&[("eileen feliz", "e.png")]);
        let r = resolve(Path::new("game"), &d, "eileen feliz", &|p| p == Path::new("game/images/e.png"));
        assert_eq!(r, Source::File(PathBuf::from("game/images/e.png")));
        let r = resolve(Path::new("game"), &d, "eileen feliz", &|p| p == Path::new("game/e.png"));
        assert_eq!(r, Source::File(PathBuf::from("game/e.png")));
        let r = resolve(Path::new("game"), &d, "eileen feliz", &|_| false);
        assert_eq!(r, Source::NotFound("e.png".into()));
    }

    #[test]
    fn autodetect_in_images() {
        let r =
            resolve(Path::new("game"), &decl(&[]), "bg cafeteria", &|p| p == Path::new("game/images/bg_cafeteria.jpg"));
        assert_eq!(r, Source::File(PathBuf::from("game/images/bg_cafeteria.jpg")));
    }

    #[test]
    fn black_is_built_in_but_can_be_redefined() {
        let r = resolve(Path::new("g"), &decl(&[]), "black", &|_| false);
        assert_eq!(r, Source::Solid((0, 0, 0)));
        let r = resolve(Path::new("g"), &decl(&[("black", "#101010")]), "black", &|_| false);
        assert_eq!(r, Source::Solid((16, 16, 16)));
    }

    #[test]
    fn decodes_png_jpg_and_webp() {
        let png: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 3, 0, 0, 0, 2, 8, 2, 0, 0, 0, 18,
            22, 241, 77, 0, 0, 0, 21, 73, 68, 65, 84, 120, 156, 99, 60, 33, 167, 193, 192, 192, 192, 192, 192, 192,
            196, 0, 3, 0, 19, 216, 1, 18, 88, 236, 170, 127, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
        ];
        let jpg: &[u8] = &[
            255, 216, 255, 224, 0, 16, 74, 70, 73, 70, 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 255, 219, 0, 67, 0, 16, 11, 12,
            14, 12, 10, 16, 14, 13, 14, 18, 17, 16, 19, 24, 40, 26, 24, 22, 22, 24, 49, 35, 37, 29, 40, 58, 51, 61, 60,
            57, 51, 56, 55, 64, 72, 92, 78, 64, 68, 87, 69, 55, 56, 80, 109, 81, 87, 95, 98, 103, 104, 103, 62, 77,
            113, 121, 112, 100, 120, 92, 101, 103, 99, 255, 219, 0, 67, 1, 17, 18, 18, 24, 21, 24, 47, 26, 26, 47, 99,
            66, 56, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
            99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
            255, 192, 0, 17, 8, 0, 2, 0, 3, 3, 1, 34, 0, 2, 17, 1, 3, 17, 1, 255, 196, 0, 31, 0, 0, 1, 5, 1, 1, 1, 1,
            1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 255, 196, 0, 181, 16, 0, 2, 1, 3, 3, 2, 4,
            3, 5, 5, 4, 4, 0, 0, 1, 125, 1, 2, 3, 0, 4, 17, 5, 18, 33, 49, 65, 6, 19, 81, 97, 7, 34, 113, 20, 50, 129,
            145, 161, 8, 35, 66, 177, 193, 21, 82, 209, 240, 36, 51, 98, 114, 130, 9, 10, 22, 23, 24, 25, 26, 37, 38,
            39, 40, 41, 42, 52, 53, 54, 55, 56, 57, 58, 67, 68, 69, 70, 71, 72, 73, 74, 83, 84, 85, 86, 87, 88, 89, 90,
            99, 100, 101, 102, 103, 104, 105, 106, 115, 116, 117, 118, 119, 120, 121, 122, 131, 132, 133, 134, 135,
            136, 137, 138, 146, 147, 148, 149, 150, 151, 152, 153, 154, 162, 163, 164, 165, 166, 167, 168, 169, 170,
            178, 179, 180, 181, 182, 183, 184, 185, 186, 194, 195, 196, 197, 198, 199, 200, 201, 202, 210, 211, 212,
            213, 214, 215, 216, 217, 218, 225, 226, 227, 228, 229, 230, 231, 232, 233, 234, 241, 242, 243, 244, 245,
            246, 247, 248, 249, 250, 255, 196, 0, 31, 1, 0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4,
            5, 6, 7, 8, 9, 10, 11, 255, 196, 0, 181, 17, 0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 119, 0, 1, 2, 3,
            17, 4, 5, 33, 49, 6, 18, 65, 81, 7, 97, 113, 19, 34, 50, 129, 8, 20, 66, 145, 161, 177, 193, 9, 35, 51, 82,
            240, 21, 98, 114, 209, 10, 22, 36, 52, 225, 37, 241, 23, 24, 25, 26, 38, 39, 40, 41, 42, 53, 54, 55, 56,
            57, 58, 67, 68, 69, 70, 71, 72, 73, 74, 83, 84, 85, 86, 87, 88, 89, 90, 99, 100, 101, 102, 103, 104, 105,
            106, 115, 116, 117, 118, 119, 120, 121, 122, 130, 131, 132, 133, 134, 135, 136, 137, 138, 146, 147, 148,
            149, 150, 151, 152, 153, 154, 162, 163, 164, 165, 166, 167, 168, 169, 170, 178, 179, 180, 181, 182, 183,
            184, 185, 186, 194, 195, 196, 197, 198, 199, 200, 201, 202, 210, 211, 212, 213, 214, 215, 216, 217, 218,
            226, 227, 228, 229, 230, 231, 232, 233, 234, 242, 243, 244, 245, 246, 247, 248, 249, 250, 255, 218, 0, 12,
            3, 1, 0, 2, 17, 3, 17, 0, 63, 0, 200, 162, 138, 43, 144, 250, 131, 255, 217,
        ];
        let webp: &[u8] = &[
            82, 73, 70, 70, 30, 0, 0, 0, 87, 69, 66, 80, 86, 80, 56, 76, 17, 0, 0, 0, 47, 2, 64, 0, 0, 7, 80, 143, 34,
            23, 165, 255, 129, 136, 232, 127, 0, 0,
        ];
        for bytes in [png, jpg, webp] {
            let img = decode(bytes).unwrap();
            assert_eq!((img.width, img.height, img.bytes.len()), (3, 2, 24));
        }
        assert!(decode(b"no es una imagen").is_err());
    }

    #[test]
    fn missing_image() {
        let r = resolve(Path::new("g"), &decl(&[]), "bg x", &|_| false);
        assert!(matches!(r, Source::NotFound(_)));
    }
}
