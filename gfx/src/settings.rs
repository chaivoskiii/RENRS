//! Player settings (`<game>/saves/ajustes.txt`).

use crate::present::CHARS_PER_SEC;

const SPEEDS: [(&str, f32); 4] = [("lenta", 28.0), ("normal", CHARS_PER_SEC), ("quick", 110.0), ("snapshot", 1.0e9)];
const AUTOS: [(&str, Option<f32>); 4] =
    [("no", None), ("lento", Some(4.0)), ("normal", Some(2.5)), ("quick", Some(1.2))];
/// Volume steps (10 = 100 %).
const VOL_MAX: u8 = 10;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    speed: u8,
    auto: u8,
    music: u8,
    sound: u8,
    pub fullscreen: bool,
    pub skip_all: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { speed: 1, auto: 0, music: VOL_MAX, sound: VOL_MAX, fullscreen: false, skip_all: true }
    }
}

/// Number of rows of the settings screen.
pub const ROWS: usize = 6;

impl Settings {
    pub fn chars_per_sec(&self) -> f32 {
        SPEEDS[usize::from(self.speed)].1
    }
    pub fn auto_delay(&self) -> Option<f32> {
        AUTOS[usize::from(self.auto)].1
    }
    /// (music, sounds), from 0.0 to 1.0.
    pub fn volumes(&self) -> (f32, f32) {
        (f32::from(self.music) / f32::from(VOL_MAX), f32::from(self.sound) / f32::from(VOL_MAX))
    }

    pub fn label(&self, row: usize) -> String {
        match row {
            0 => format!("Text speed: {}", SPEEDS[usize::from(self.speed)].0),
            1 => format!("Auto advance: {}", AUTOS[usize::from(self.auto)].0),
            2 => format!("Music volume: {} %", u32::from(self.music) * 10),
            3 => format!("Sound volume: {} %", u32::from(self.sound) * 10),
            5 => format!("Skip: {}", if self.skip_all { "all" } else { "only read text" }),
            _ => format!("Full screen: {}", if self.fullscreen { "yes" } else { "no" }),
        }
    }

    /// Changes row `row` one step towards `delta` (±1), wrapping at the ends.
    pub fn adjust(&mut self, row: usize, delta: i32) {
        let cycle = |v: &mut u8, n: u8| *v = (i32::from(*v) + delta).rem_euclid(i32::from(n)) as u8;
        match row {
            0 => cycle(&mut self.speed, SPEEDS.len() as u8),
            1 => cycle(&mut self.auto, AUTOS.len() as u8),
            2 => cycle(&mut self.music, VOL_MAX + 1),
            3 => cycle(&mut self.sound, VOL_MAX + 1),
            4 => self.fullscreen = !self.fullscreen,
            5 => self.skip_all = !self.skip_all,
            _ => {}
        }
    }

    pub fn encode(&self) -> String {
        format!(
            "speed={}\nauto={}\nmusic={}\nsound={}\nfullscreen={}\nskip_all={}\n",
            self.speed,
            self.auto,
            self.music,
            self.sound,
            u8::from(self.fullscreen),
            u8::from(self.skip_all)
        )
    }

    /// Unknown or invalid lines are ignored; values are cut to their range.
    pub fn decode(text: &str) -> Settings {
        let mut s = Settings::default();
        for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
            let Ok(v) = v.trim().parse::<u8>() else { continue };
            match k.trim() {
                "speed" => s.speed = v.min(SPEEDS.len() as u8 - 1),
                "auto" => s.auto = v.min(AUTOS.len() as u8 - 1),
                "music" => s.music = v.min(VOL_MAX),
                "sound" => s.sound = v.min(VOL_MAX),
                "fullscreen" => s.fullscreen = v != 0,
                "skip_all" => s.skip_all = v != 0,
                _ => {}
            }
        }
        s
    }
}
