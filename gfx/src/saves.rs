//! Save files (`<game>/saves/*.sav`): plain text, no macroquad dependencies.

use crate::history::{self, LogEntry};
use crate::present::{Checkpoint, NvlLine, Scene, Shown, Sprite};
use renrs::save::{decode_vars, encode_vars, escape, unescape};
use renrs::Snapshot;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const SLOTS: u8 = 6;
const HEADER: &str = "renrs-save 1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Quick,
    Num(u8),
}

impl Slot {
    pub fn title(self) -> String {
        match self {
            Slot::Quick => "Quick".into(),
            Slot::Num(n) => format!("Slot {n}"),
        }
    }

    pub fn path(self, dir: &Path) -> PathBuf {
        dir.join(match self {
            Slot::Quick => "rapida.sav".into(),
            Slot::Num(n) => format!("ranura{n}.sav"),
        })
    }

    pub fn all() -> impl Iterator<Item = Slot> {
        std::iter::once(Slot::Quick).chain((1..=SLOTS).map(Slot::Num))
    }
}

pub fn encode(cp: &Checkpoint, preview: &str) -> String {
    let mut out = format!("{HEADER}\npreview\t{}\n{}", escape(preview), cp.snap.encode());
    if let Some(bg) = &cp.scene.bg {
        out.push_str(&format!("bg\t{}\n", escape(bg)));
    }
    for l in &cp.scene.nvl {
        let (who, color) = (l.who.as_deref().unwrap_or_default(), l.color.as_deref().unwrap_or_default());
        out.push_str(&format!("nvl\t{}\t{}\t{}\n", escape(who), escape(color), escape(&l.text)));
    }
    for s in &cp.scene.sprites {
        out.push_str(&format!("sprite\t{}\t{}", escape(&s.tag), s.xalign));
        for a in &s.attrs {
            out.push('\t');
            out.push_str(&escape(a));
        }
        out.push('\n');
        // Separate line so old saves still load.
        out.push_str(&format!("layer\t{}\t{}\t{}\n", escape(&s.tag), s.yalign, s.zorder));
        if !s.atl.is_empty() {
            let names: Vec<String> = s.atl.iter().map(|n| escape(n)).collect();
            out.push_str(&format!("atl\t{}\t{}\n", escape(&s.tag), names.join("\t")));
        }
    }
    for (name, args) in &cp.screens {
        out.push_str(&format!("screen\t{}\n", escape(name)));
        // Each argument, with the same format as a variable.
        for (param, value) in args {
            let line = encode_vars(&BTreeMap::from([(param.clone(), value.clone())]));
            out.push_str(&format!("arg\t{}\t{line}", escape(name)));
        }
    }
    for (channel, file) in &cp.music {
        out.push_str(&format!("music\t{}\t{}\n", escape(channel), escape(file)));
    }
    out
}

pub fn decode(text: &str) -> Result<Checkpoint, String> {
    if text.lines().next() != Some(HEADER) {
        return Err("it is not a renrs save (or it is from another version)".into());
    }
    let snap = Snapshot::decode(text).map_err(|e| e.to_string())?;
    let mut scene = Scene::default();
    let mut music = BTreeMap::new();
    let mut screens: Vec<Shown> = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f.as_slice() {
            ["bg", bg] => scene.bg = Some(unescape(bg)),
            ["nvl", who, color, text] => {
                let some = |s: &str| (!s.is_empty()).then(|| unescape(s));
                scene.nvl.push(NvlLine { who: some(who), color: some(color), text: unescape(text) });
            }
            ["sprite", tag, x, attrs @ ..] => {
                let tag = unescape(tag);
                let attrs: Vec<String> = attrs.iter().map(|a| unescape(a)).collect();
                let key =
                    std::iter::once(tag.as_str()).chain(attrs.iter().map(String::as_str)).collect::<Vec<_>>().join(" ");
                let xalign = x.parse().map_err(|_| "damaged save file")?;
                scene.sprites.push(Sprite {
                    tag,
                    key,
                    attrs,
                    xalign,
                    yalign: 1.0,
                    zorder: 0,
                    atl: Vec::new(),
                    since: 0.0,
                });
            }
            ["layer", tag, y, z] => {
                let tag = unescape(tag);
                if let Some(s) = scene.sprites.iter_mut().find(|s| s.tag == tag) {
                    s.yalign = y.parse().map_err(|_| "damaged save file")?;
                    s.zorder = z.parse().map_err(|_| "damaged save file")?;
                }
            }
            ["atl", tag, names @ ..] => {
                let tag = unescape(tag);
                if let Some(s) = scene.sprites.iter_mut().find(|s| s.tag == tag) {
                    s.atl = names.iter().map(|n| unescape(n)).collect();
                }
            }
            ["screen", name] => screens.push((unescape(name), Vec::new())),
            ["arg", name, var @ ..] => {
                let name = unescape(name);
                if let Some((_, args)) = screens.iter_mut().find(|(n, _)| *n == name) {
                    args.extend(decode_vars(&var.join("\t")));
                }
            }
            ["music", channel, file] => {
                music.insert(unescape(channel), unescape(file));
            }
            _ => {}
        }
    }
    Ok(Checkpoint { snap, scene, music, screens, entry: None })
}

/// [`renrs::save::write_atomic`] with the error already written.
pub fn write_atomic(path: &Path, content: &str) -> Result<(), String> {
    renrs::save::write_atomic(path, content).map_err(|e| format!("could not write '{}': {e}", path.display()))
}

/// The save and the dialogue history it had.
pub fn read(path: &Path) -> Result<(Checkpoint, Vec<LogEntry>), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("could not read '{}': {e}", path.display()))?;
    Ok((decode(&text)?, history::decode(&text)))
}

pub struct Info {
    pub preview: String,
    pub modified: SystemTime,
}

pub fn info(path: &Path) -> Option<Info> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let text = std::fs::read_to_string(path).ok()?;
    let preview = text.lines().find_map(|l| l.strip_prefix("preview\t")).map(unescape).unwrap_or_default();
    Some(Info { preview, modified })
}

/// The most recent save.
pub fn newest(dir: &Path) -> Option<Slot> {
    Slot::all().filter_map(|s| info(&s.path(dir)).map(|i| (i.modified, s))).max_by_key(|(t, _)| *t).map(|(_, s)| s)
}

/// "5 min ago", "2 days ago"…
pub fn ago(t: SystemTime) -> String {
    let s = t.elapsed().map_or(0, |d| d.as_secs());
    match s {
        0..=59 => "ahora".into(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86_399 => format!("{} h ago", s / 3600),
        _ => format!("{} d ago", s / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use renrs::Engine;

    #[test]
    fn save_keeps_transforms_and_screens() {
        let src = "transform t:\n    xalign 0.2\nscreen hud:\n    text \"hola\"\nlabel start:\n    show a at right, t zorder 3\n    show screen hud\n    \"x\"\n";
        let mut p = crate::present::Presenter::new(Engine::from_source(src).unwrap());
        p.update(0.0, false, false);
        let cp = p.checkpoint().unwrap().clone();
        let back = decode(&encode(&cp, "vista")).unwrap();
        assert_eq!(back.screens, vec![("hud".to_string(), Vec::new())]);
        let s = &back.scene.sprites[0];
        assert_eq!((s.atl.clone(), s.zorder, s.xalign), (vec!["t".to_string()], 3, 1.0));
    }
}
