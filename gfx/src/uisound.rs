//! Interface sounds, synthesized (no files).

/// What the player just did in a menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiSound {
    /// The highlighted option changed.
    Hover,
    /// Chose something.
    Click,
}

/// Menu state needed to decide the sound.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Focus {
    /// Application screen (any number that identifies it).
    pub screen: u8,
    pub cursor: usize,
    /// Highlighted option of the script menu, if any.
    pub choice: Option<usize>,
}

pub fn sound_for(before: Focus, after: Focus) -> Option<UiSound> {
    if before.screen != after.screen || (before.choice.is_some() && after.choice.is_none()) {
        Some(UiSound::Click)
    } else if before.cursor != after.cursor || (before.choice.is_some() && before.choice != after.choice) {
        Some(UiSound::Hover)
    } else {
        None
    }
}

/// 16 bit mono WAV: a short tone that fades.
#[cfg_attr(not(feature = "audio"), allow(dead_code))]
pub fn wav(sound: UiSound) -> Vec<u8> {
    const RATE: u32 = 22_050;
    let (from, to, secs, volume) = match sound {
        UiSound::Hover => (880.0f32, 880.0f32, 0.045f32, 0.16f32),
        UiSound::Click => (660.0, 990.0, 0.11, 0.3),
    };
    let samples = (RATE as f32 * secs) as u32;
    let mut out = Vec::with_capacity(44 + samples as usize * 2);
    out.extend(b"RIFF");
    out.extend((36 + samples * 2).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    for v in [1u16, 1] {
        out.extend(v.to_le_bytes());
    }
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    for v in [2u16, 16] {
        out.extend(v.to_le_bytes());
    }
    out.extend(b"data");
    out.extend((samples * 2).to_le_bytes());
    let mut phase = 0.0f32;
    for i in 0..samples {
        let t = i as f32 / samples as f32;
        phase += (from + (to - from) * t) / RATE as f32 * std::f32::consts::TAU;
        // 3 ms attack and fall to silence so it does not click.
        let envelope = (i as f32 / (RATE as f32 * 0.003)).min(1.0) * (1.0 - t).powi(2);
        out.extend(((phase.sin() * envelope * volume * i16::MAX as f32) as i16).to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn when_it_sounds_and_format() {
        let base = Focus { screen: 0, cursor: 0, choice: None };
        assert_eq!(sound_for(base, base), None);
        assert_eq!(sound_for(base, Focus { cursor: 1, ..base }), Some(UiSound::Hover));
        assert_eq!(sound_for(base, Focus { screen: 1, ..base }), Some(UiSound::Click));
        let menu = Focus { choice: Some(0), ..base };
        assert_eq!(sound_for(base, menu), None, "que aparezca un menú no suena");
        assert_eq!(sound_for(menu, base), Some(UiSound::Click));
        let w = wav(UiSound::Click);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(w.len(), 44 + u32::from_le_bytes([w[40], w[41], w[42], w[43]]) as usize);
    }
}
