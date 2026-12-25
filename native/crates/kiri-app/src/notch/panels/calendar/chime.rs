//! The sound of a finished timer: two taps on wooden bars falling a fourth, then a softer answer
//! that starts lower and comes to rest on the same bar. Computed, so there is no file to ship.
use std::f32::consts::TAU;
use std::sync::OnceLock;

const RATE: u32 = 32_000;
const LENGTH: f32 = 1.9;
/// The end of the sound fades over this long, to stop without a click.
const FADE_OUT: f32 = 0.3;
const PEAK: f32 = 0.22;

/// One tap: when (s), the pitch (Hz) and how hard (0..1).
struct Tap {
    at: f32,
    pitch: f32,
    force: f32,
}

const E5: f32 = 659.26;
const D5: f32 = 587.33;
const B4: f32 = 493.88;

const TAPS: [Tap; 4] = [
    Tap {
        at: 0.,
        pitch: E5,
        force: 1.,
    },
    Tap {
        at: 0.19,
        pitch: B4,
        force: 0.9,
    },
    Tap {
        at: 0.68,
        pitch: D5,
        force: 0.55,
    },
    Tap {
        at: 0.87,
        pitch: B4,
        force: 0.5,
    },
];

impl Tap {
    /// `t` seconds into the chime. Wood: a round body that dies away soon, and at the start a
    /// little of the bar's second mode, which is not a harmonic of the first.
    fn sample(&self, t: f32) -> f32 {
        let t = t - self.at;
        if t <= 0. {
            return 0.;
        }
        let attack = (t / 0.004).min(1.);
        let body = (TAU * self.pitch * t).sin() * (-t / 0.16).exp();
        let knock = (TAU * self.pitch * 2.76 * t).sin() * (-t / 0.03).exp();
        self.force * attack * (body + 0.3 * knock)
    }
}

/// The chime in -1..1. It starts and ends at rest.
fn samples() -> Vec<f32> {
    let count = (LENGTH * RATE as f32) as usize;
    let mut out: Vec<f32> = (0..count)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let left = (count - 1 - i) as f32 / RATE as f32;
            let fade = (left / FADE_OUT).min(1.);
            fade * TAPS.iter().map(|tap| tap.sample(t)).sum::<f32>()
        })
        .collect();
    let loudest = out.iter().fold(0f32, |max, v| max.max(v.abs()));
    for v in &mut out {
        *v *= PEAK / loudest;
    }
    out
}

/// A 16-bit mono PCM WAV file of `samples`.
fn wav(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s * i16::MAX as f32) as i16).to_le_bytes());
    }
    out
}

/// Windows reads it while it plays, after the call returned: it must never be freed.
static WAV: OnceLock<Vec<u8>> = OnceLock::new();

/// Plays the chime without waiting for it.
pub fn play() {
    crate::app::system_thread(|| {
        crate::platform::audio::play_wav(WAV.get_or_init(|| wav(&samples())));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|v| v * v).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn it_is_short_and_not_loud() {
        let s = samples();
        let seconds = s.len() as f32 / RATE as f32;
        assert!((1.5..=2.2).contains(&seconds));
        let peak = s.iter().fold(0f32, |max, v| max.max(v.abs()));
        assert!((0.15..=0.3).contains(&peak), "peak {peak}");
        let tenth = RATE as usize / 10;
        let loudest = s.windows(tenth).step_by(80).map(rms).fold(0., f32::max);
        assert!((0.07..=0.09).contains(&loudest), "loudest {loudest}");
        // Still there at the answer, a second in.
        assert!(rms(&s[RATE as usize - tenth..RATE as usize]) > 0.015);
    }

    #[test]
    fn it_starts_at_once_and_ends_in_silence() {
        let s = samples();
        assert!(s[0].abs() < 1e-4 && s[s.len() - 1].abs() < 1e-4);
        let tenth = RATE as usize / 10;
        assert!(rms(&s[..tenth / 2]) > 0.03);
        assert!(rms(&s[s.len() - tenth..]) < 0.001);
    }

    #[test]
    fn wav_is_a_valid_pcm_file() {
        let s = samples();
        let w = wav(&s);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(w.len(), 44 + s.len() * 2);
        let len = u32::from_le_bytes([w[40], w[41], w[42], w[43]]) as usize;
        assert_eq!(len, s.len() * 2);
    }
}
