//! The timer's completion chime (`playTimerChime` in src/App.tsx). The web UI synthesized
//! it with Web Audio; here the same soft rising bell arpeggio (A5–C#6–E6 with a quiet
//! octave harmonic) is rendered once into a WAV buffer and played with `PlaySoundW`.
use std::sync::OnceLock;

const RATE: u32 = 32_000;
const MASTER: f32 = 0.45;
const PEAK: f32 = 0.32;
const FLOOR: f32 = 0.0001;
/// (frequency, start offset in s).
const NOTES: [(f32, f32); 3] = [(880.0, 0.0), (1108.73, 0.18), (1318.51, 0.36)];
const ATTACK: f32 = 0.02;
const DECAY_END: f32 = 1.4;
const NOTE_END: f32 = 1.5;
/// Web Audio started 20 ms after "now".
const LEAD: f32 = 0.02;

/// `exponentialRampToValueAtTime` envelope of one note at `t` s after its start.
fn envelope(t: f32) -> f32 {
    if !(0.0..NOTE_END).contains(&t) {
        0.0
    } else if t < ATTACK {
        FLOOR * (PEAK / FLOOR).powf(t / ATTACK)
    } else if t < DECAY_END {
        PEAK * (FLOOR / PEAK).powf((t - ATTACK) / (DECAY_END - ATTACK))
    } else {
        FLOOR
    }
}

/// Mono samples of the chime, -1..1.
pub fn samples() -> Vec<f32> {
    let total = LEAD + NOTES[NOTES.len() - 1].1 + NOTE_END;
    let n = (total * RATE as f32) as usize;
    let tau = std::f32::consts::TAU;
    (0..n)
        .map(|i| {
            let t = i as f32 / RATE as f32 - LEAD;
            let v: f32 = NOTES
                .iter()
                .map(|&(freq, at)| {
                    let local = t - at;
                    let env = envelope(local);
                    if env == 0.0 {
                        return 0.0;
                    }
                    let base = (tau * freq * local).sin();
                    let harmonic = (tau * freq * 2.01 * local).sin() * 0.12;
                    (base + harmonic) * env
                })
                .sum();
            (v * MASTER).clamp(-1.0, 1.0)
        })
        .collect()
}

/// A 16-bit mono PCM WAV file of `samples`.
pub fn wav(samples: &[f32]) -> Vec<u8> {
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

static WAV: OnceLock<Vec<u8>> = OnceLock::new();

/// Plays the chime asynchronously (the buffer lives for the process).
pub fn play() {
    std::thread::spawn(|| {
        let bytes = WAV.get_or_init(|| wav(&samples()));
        use windows::core::PCWSTR;
        use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
        unsafe {
            let _ = PlaySoundW(
                PCWSTR(bytes.as_ptr() as *const u16),
                None,
                SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_rises_then_decays() {
        assert_eq!(envelope(-0.1), 0.0);
        assert!((envelope(ATTACK) - PEAK).abs() < 1e-3);
        assert!(envelope(0.5) < PEAK && envelope(0.5) > envelope(1.0));
        assert_eq!(envelope(NOTE_END), 0.0);
    }

    #[test]
    fn wav_is_a_valid_pcm_file() {
        let s = samples();
        assert!(s.iter().all(|v| v.abs() <= 1.0));
        assert!(s.iter().any(|v| v.abs() > 0.05));
        let w = wav(&s);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(w.len(), 44 + s.len() * 2);
        let len = u32::from_le_bytes([w[40], w[41], w[42], w[43]]) as usize;
        assert_eq!(len, s.len() * 2);
    }
}
