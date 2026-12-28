//! Audio by channels (`music`, `sound`, ...). With the `audio` feature it plays OGG/WAV;
//! without it the orders are ignored (with one warning) so no system libraries are needed.

#[cfg(feature = "audio")]
mod imp {
    use crate::present::AudioCmd;
    use crate::uisound::{self, UiSound};
    use macroquad::audio::{load_sound_from_bytes, play_sound, set_sound_volume, stop_sound, PlaySoundParams, Sound};
    use std::collections::{HashMap, HashSet};
    use std::future::Future;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::path::PathBuf;
    use std::task::Poll;

    struct Chan {
        sound: Sound,
        vol: f32,
        target: f32,
        /// Volume change per second (0 = immediate).
        rate: f32,
        stop_when_silent: bool,
    }

    /// `load_sound_from_bytes` panics with a damaged file or a format it does not
    /// accept (mp3, more than two channels): here it becomes an error and the game goes on.
    async fn load(bytes: &[u8]) -> Result<Sound, String> {
        let mut loading = std::pin::pin!(load_sound_from_bytes(bytes));
        std::future::poll_fn(|cx| match catch_unwind(AssertUnwindSafe(|| loading.as_mut().poll(cx))) {
            Ok(state) => state.map(|r| r.map_err(|e| format!("{e:?}"))),
            Err(_) => Poll::Ready(Err("damaged file or format not accepted (use OGG or WAV)".to_string())),
        })
        .await
    }

    pub struct Audio {
        ui: std::collections::HashMap<UiSound, Sound>,
        root: PathBuf,
        channels: HashMap<String, Chan>,
        cache: HashMap<String, Option<Sound>>,
        warned: HashSet<String>,
        warnings: Vec<String>,
        /// Volume chosen by the player: (music, sounds).
        master: (f32, f32),
    }

    fn level(master: (f32, f32), channel: &str) -> f32 {
        if channel == "music" {
            master.0
        } else {
            master.1
        }
    }

    impl Audio {
        pub fn set_volumes(&mut self, music: f32, sound: f32) {
            if self.master == (music, sound) {
                return;
            }
            self.master = (music, sound);
            for (name, c) in &self.channels {
                set_sound_volume(&c.sound, c.vol * level(self.master, name));
            }
        }

        pub fn new(root: PathBuf) -> Audio {
            Audio {
                ui: Default::default(),
                root,
                channels: HashMap::new(),
                cache: HashMap::new(),
                warned: HashSet::new(),
                warnings: Vec::new(),
                master: (1.0, 1.0),
            }
        }

        pub fn take_warnings(&mut self) -> Vec<String> {
            std::mem::take(&mut self.warnings)
        }

        fn warn_once(&mut self, key: &str, msg: String) {
            if self.warned.insert(key.to_string()) {
                self.warnings.push(msg);
            }
        }

        async fn sound(&mut self, file: &str) -> Option<Sound> {
            if let Some(s) = self.cache.get(file) {
                return s.clone();
            }
            let path = self.root.join(file);
            let loaded = match std::fs::read(&path) {
                Ok(bytes) => match load(&bytes).await {
                    Ok(s) => Some(s),
                    Err(e) => {
                        self.warn_once(file, format!("could not decode '{}': {e}", path.display()));
                        None
                    }
                },
                Err(e) => {
                    self.warn_once(file, format!("audio '{}' not found: {e}", path.display()));
                    None
                }
            };
            self.cache.insert(file.to_string(), loaded.clone());
            loaded
        }

        /// Interface sound, at the "sounds" volume.
        pub async fn ui(&mut self, sound: UiSound) {
            if let std::collections::hash_map::Entry::Vacant(slot) = self.ui.entry(sound) {
                let Ok(loaded) = load(&uisound::wav(sound)).await else { return };
                slot.insert(loaded);
            }
            let volume = level(self.master, "sound");
            play_sound(&self.ui[&sound], PlaySoundParams { looped: false, volume });
        }

        pub async fn handle(&mut self, cmd: AudioCmd) {
            match cmd {
                AudioCmd::Play { channel, file, fadein, looped } => {
                    if let Some(old) = self.channels.remove(&channel) {
                        stop_sound(&old.sound);
                    }
                    let Some(sound) = self.sound(&file).await else { return };
                    let start = if fadein > 0.0 { 0.0 } else { 1.0 };
                    play_sound(&sound, PlaySoundParams { looped, volume: start * level(self.master, &channel) });
                    self.channels.insert(
                        channel,
                        Chan {
                            sound,
                            vol: start,
                            target: 1.0,
                            rate: if fadein > 0.0 { 1.0 / fadein } else { 0.0 },
                            stop_when_silent: false,
                        },
                    );
                }
                AudioCmd::Stop { channel, fadeout } => {
                    if fadeout <= 0.0 {
                        if let Some(c) = self.channels.remove(&channel) {
                            stop_sound(&c.sound);
                        }
                    } else if let Some(c) = self.channels.get_mut(&channel) {
                        c.target = 0.0;
                        c.rate = c.vol.max(0.01) / fadeout;
                        c.stop_when_silent = true;
                    }
                }
            }
        }

        /// Applies fade in and fade out.
        pub fn update(&mut self, dt: f32) {
            let mut finished = Vec::new();
            for (name, c) in self.channels.iter_mut() {
                if c.vol != c.target {
                    let step = c.rate * dt;
                    c.vol = if c.rate <= 0.0 || (c.target - c.vol).abs() <= step {
                        c.target
                    } else if c.target > c.vol {
                        c.vol + step
                    } else {
                        c.vol - step
                    };
                    set_sound_volume(&c.sound, c.vol * level(self.master, name));
                }
                if c.stop_when_silent && c.vol <= 0.0 {
                    finished.push(name.clone());
                }
            }
            for name in finished {
                if let Some(c) = self.channels.remove(&name) {
                    stop_sound(&c.sound);
                }
            }
        }
    }
}

#[cfg(not(feature = "audio"))]
mod imp {
    use crate::present::AudioCmd;
    use crate::uisound::UiSound;
    use std::path::PathBuf;

    pub struct Audio {
        warned: bool,
        warnings: Vec<String>,
    }

    impl Audio {
        pub fn new(_root: PathBuf) -> Audio {
            Audio { warned: false, warnings: Vec::new() }
        }

        pub fn take_warnings(&mut self) -> Vec<String> {
            std::mem::take(&mut self.warnings)
        }

        pub fn set_volumes(&mut self, _music: f32, _sound: f32) {}

        pub async fn ui(&mut self, _sound: UiSound) {}

        pub async fn handle(&mut self, cmd: AudioCmd) {
            if matches!(cmd, AudioCmd::Play { .. }) && !self.warned {
                self.warned = true;
                self.warnings.push("audio off: compile with `--features audio` to hear music and sounds".into());
            }
        }

        pub fn update(&mut self, _dt: f32) {}
    }
}

pub use imp::Audio;
