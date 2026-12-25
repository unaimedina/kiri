//! The five bars of the music visualizer, from what the default output is playing.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};
use windows::core::{Error, Result, GUID};
use windows::Win32::Media::Audio::{
    IAudioCaptureClient, IAudioClient, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_UNSUPPORTED_FORMAT,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::{CoTaskMemFree, CLSCTX_ALL};

use crate::bus::{self, Event};
use crate::com::ComScope;
use crate::state::{ANY_MEDIA_PLAYING, SHUTTING_DOWN};

const BARS: usize = 5;
/// Samples per analysis.
const WINDOW: usize = 512;

/// The FFT bins of each bar, and its weight: high notes carry less energy.
const BANDS: [(std::ops::Range<usize>, f32); BARS] = [
    (1..2, 1.2),
    (2..6, 1.2),
    (6..18, 1.5),
    (18..60, 2.8),
    (60..200, 5.0),
];

/// Turns sound into bar heights that keep moving at any loudness.
struct Analyzer {
    fft: Arc<dyn Fft<f32>>,
    hann: Vec<f32>,
    /// Mono samples waiting for a complete window.
    pending: Vec<f32>,
    /// The recent maximum of each band, which sets its scale.
    peaks: [f32; BARS],
    bars: [f32; BARS],
}

impl Analyzer {
    fn new() -> Self {
        let step = std::f32::consts::TAU / WINDOW as f32;
        Self {
            fft: FftPlanner::new().plan_fft_forward(WINDOW),
            hann: (0..WINDOW)
                .map(|n| 0.5 * (1.0 - (step * n as f32).cos()))
                .collect(),
            pending: Vec::new(),
            peaks: [0.01; BARS],
            bars: [0.1; BARS],
        }
    }

    fn band_energies(&self, samples: &[f32]) -> [f32; BARS] {
        let mut spectrum: Vec<_> = samples
            .iter()
            .zip(&self.hann)
            .map(|(sample, weight)| Complex::new(sample * weight, 0.0))
            .collect();
        self.fft.process(&mut spectrum);
        BANDS.map(|(bins, weight)| {
            let count = bins.len() as f32;
            spectrum[bins].iter().map(|bin| bin.norm()).sum::<f32>() / count * weight
        })
    }

    fn advance(&mut self, energies: [f32; BARS]) {
        for ((energy, peak), bar) in energies.iter().zip(&mut self.peaks).zip(&mut self.bars) {
            *peak = if *energy > *peak {
                *energy
            } else {
                *peak * 0.99
            };
            let target = (energy / peak.max(0.12)).min(1.0).powf(0.75);
            // Bars rise faster than they fall.
            let inertia = if target > *bar { 0.10 } else { 0.20 };
            *bar = (*bar * inertia + target * (1.0 - inertia)).clamp(0.18, 1.0);
        }
    }

    /// The bars after the last complete window, if there was one.
    fn analyze(&mut self) -> Option<[f32; BARS]> {
        let pending = std::mem::take(&mut self.pending);
        let (windows, rest) = pending.as_chunks::<WINDOW>();
        for window in windows {
            self.advance(self.band_energies(window));
        }
        self.pending = rest.to_vec();
        (!windows.is_empty()).then_some(self.bars)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Encoding {
    Int16,
    Int24,
    Int32,
    Float32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Format {
    encoding: Encoding,
    channels: usize,
}

impl Format {
    fn new(tag: u32, bits: u16, channels: u16) -> Option<Self> {
        let encoding = match (tag, bits) {
            (1, 16) => Encoding::Int16,
            (1, 24) => Encoding::Int24,
            (1, 32) => Encoding::Int32,
            (3, 32) => Encoding::Float32,
            _ => return None,
        };
        (channels > 0).then_some(Self {
            encoding,
            channels: channels.into(),
        })
    }

    /// # Safety
    /// `wave` must point to a whole format, with the extension its `cbSize` announces.
    unsafe fn read(wave: *const WAVEFORMATEX) -> Option<Self> {
        const EXTENSIBLE: u16 = 0xFFFE;
        /// Extended formats are this id with the classic tag as its first field.
        const TAGGED: GUID = GUID::from_u128(0x00000000_0000_0010_8000_00aa00389b71);
        let basic = wave.read_unaligned();
        let tag = if basic.wFormatTag == EXTENSIBLE && basic.cbSize >= 22 {
            let id = wave
                .cast::<WAVEFORMATEXTENSIBLE>()
                .read_unaligned()
                .SubFormat;
            if (GUID { data1: 0, ..id }) != TAGGED {
                return None;
            }
            id.data1
        } else {
            basic.wFormatTag.into()
        };
        Self::new(tag, basic.wBitsPerSample, basic.nChannels)
    }

    fn frame_bytes(self) -> usize {
        self.channels
            * match self.encoding {
                Encoding::Int16 => 2,
                Encoding::Int24 => 3,
                Encoding::Int32 | Encoding::Float32 => 4,
            }
    }

    /// Appends the frames in `data`, with their channels averaged.
    fn mix_into(self, data: &[u8], mono: &mut Vec<f32>) {
        fn average<const N: usize>(frame: &[u8], decode: impl Fn([u8; N]) -> f32) -> f32 {
            let samples = frame.as_chunks::<N>().0;
            samples.iter().map(|raw| decode(*raw)).sum::<f32>() / samples.len() as f32
        }
        const FULL_SCALE: f32 = 2_147_483_648.0;
        let frames = data.chunks_exact(self.frame_bytes());
        mono.extend(frames.map(|frame| match self.encoding {
            Encoding::Int16 => average(frame, |raw| f32::from(i16::from_le_bytes(raw)) / 32_768.0),
            Encoding::Int24 => average(frame, |[a, b, c]| {
                i32::from_le_bytes([0, a, b, c]) as f32 / FULL_SCALE
            }),
            Encoding::Int32 => average(frame, |raw| i32::from_le_bytes(raw) as f32 / FULL_SCALE),
            Encoding::Float32 => average(frame, |raw| {
                let sample = f32::from_le_bytes(raw);
                if sample.is_finite() {
                    sample
                } else {
                    0.0
                }
            }),
        }));
    }
}

/// A recording of what the default output plays.
struct Loopback {
    device_id: String,
    client: IAudioClient,
    packets: IAudioCaptureClient,
    format: Format,
}

impl Loopback {
    fn open() -> Result<Self> {
        const ONE_SECOND: i64 = 10_000_000;
        let (device, device_id) = super::default_output()?;
        // SAFETY: the format is owned here: read, used and freed once.
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let wave = client.GetMixFormat()?;
            let format = Format::read(wave);
            let started = client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                ONE_SECOND,
                0,
                wave,
                None,
            );
            CoTaskMemFree(Some(wave.cast_const().cast()));
            started?;
            let format = format.ok_or_else(|| Error::from(AUDCLNT_E_UNSUPPORTED_FORMAT))?;
            let packets = client.GetService()?;
            client.Start()?;
            Ok(Self {
                device_id,
                client,
                packets,
                format,
            })
        }
    }

    /// Takes everything recorded since the last call, into `mono` if there is one.
    fn drain(&self, mut mono: Option<&mut Vec<f32>>) -> Result<()> {
        // SAFETY: the buffer holds `frames` frames of the mix format until it is released.
        unsafe {
            while self.packets.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                self.packets
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if let Some(mono) = &mut mono {
                    if data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                        mono.resize(mono.len() + frames as usize, 0.0);
                    } else {
                        let size = frames as usize * self.format.frame_bytes();
                        self.format
                            .mix_into(std::slice::from_raw_parts(data, size), mono);
                    }
                }
                self.packets.ReleaseBuffer(frames)?;
            }
        }
        Ok(())
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        // SAFETY: a plain call on a live COM object.
        let _ = unsafe { self.client.Stop() };
    }
}

fn stopping() -> bool {
    SHUTTING_DOWN.load(Ordering::Relaxed)
}

/// Follows one output until it fails or another one becomes the default.
fn follow(analyzer: &mut Analyzer) -> Result<()> {
    let output = Loopback::open()?;
    let mut checked = Instant::now();
    while !stopping() {
        // At most one event per round: each one wakes the interface.
        thread::sleep(Duration::from_millis(32));
        if ANY_MEDIA_PLAYING.load(Ordering::Relaxed) {
            output.drain(Some(&mut analyzer.pending))?;
            if let Some(bars) = analyzer.analyze() {
                bus::emit(Event::AudioVisualization(bars.to_vec()));
            }
        } else {
            output.drain(None)?;
        }
        if checked.elapsed() >= super::DEVICE_CHECK {
            checked = Instant::now();
            if super::default_output()?.1 != output.device_id {
                break;
            }
        }
    }
    Ok(())
}

pub(super) fn run() {
    let _com = ComScope::enter();
    let mut analyzer = Analyzer::new();
    while !stopping() {
        let _ = follow(&mut analyzer);
        analyzer.pending.clear();
        // Windows takes a moment to settle on the new output.
        thread::sleep(Duration::from_millis(2500));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(frequency: f32, count: usize) -> Vec<f32> {
        (0..count)
            .map(|n| (std::f32::consts::TAU * frequency * n as f32 / 48_000.0).sin() * 0.5)
            .collect()
    }

    #[test]
    fn silence_leaves_the_bars_at_their_minimum() {
        let mut analyzer = Analyzer::new();
        analyzer.pending = vec![0.0; WINDOW * 20];
        assert_eq!(analyzer.analyze(), Some([0.18; BARS]));
    }

    #[test]
    fn a_tone_moves_its_own_bar() {
        let mut analyzer = Analyzer::new();
        let energies = analyzer.band_energies(&sine(1000.0, WINDOW));
        assert!((0..BARS).all(|bar| bar == 2 || energies[bar] < energies[2]));
        analyzer.pending = sine(1000.0, WINDOW * 4);
        let bars = analyzer.analyze().unwrap();
        assert!(bars.iter().all(|bar| (0.18..=1.0).contains(bar)));
        assert!(bars[2] > 0.9);
    }

    #[test]
    fn an_incomplete_window_waits_for_the_rest() {
        let mut analyzer = Analyzer::new();
        analyzer.pending = vec![0.0; WINDOW - 1];
        assert_eq!(analyzer.analyze(), None);
        analyzer.pending.extend([0.0, 0.0]);
        assert!(analyzer.analyze().is_some());
        assert_eq!(analyzer.pending.len(), 1);
    }

    fn mix(format: Format, data: &[u8]) -> Vec<f32> {
        let mut mono = Vec::new();
        format.mix_into(data, &mut mono);
        mono
    }

    #[test]
    fn samples_are_decoded_to_full_scale_one() {
        let format = |tag, bits, channels| Format::new(tag, bits, channels).unwrap();
        assert_eq!(mix(format(1, 16, 1), &i16::MIN.to_le_bytes()), [-1.0]);
        assert_eq!(mix(format(1, 24, 1), &[0, 0, 0x40]), [0.5]);
        assert_eq!(mix(format(1, 32, 1), &(1_i32 << 30).to_le_bytes()), [0.5]);
        assert_eq!(mix(format(3, 32, 1), &1.0_f32.to_le_bytes()), [1.0]);
        assert_eq!(mix(format(3, 32, 1), &f32::NAN.to_le_bytes()), [0.0]);
        let stereo = [0.5_f32.to_le_bytes(), (-0.5_f32).to_le_bytes()].concat();
        assert_eq!(mix(format(3, 32, 2), &stereo), [0.0]);
    }

    #[test]
    fn unknown_formats_are_refused() {
        assert_eq!(Format::new(3, 32, 0), None);
        assert_eq!(Format::new(1, 8, 2), None);
        assert_eq!(Format::new(2, 16, 2), None);
    }

    #[test]
    fn extended_formats_carry_their_tag_in_the_id() {
        let mut wave = WAVEFORMATEXTENSIBLE::default();
        wave.Format.wFormatTag = 0xFFFE;
        wave.Format.cbSize = 22;
        wave.Format.wBitsPerSample = 32;
        wave.Format.nChannels = 2;
        wave.SubFormat = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
        let read =
            |wave: &WAVEFORMATEXTENSIBLE| unsafe { Format::read(std::ptr::from_ref(wave).cast()) };
        assert_eq!(read(&wave), Format::new(3, 32, 2));
        wave.SubFormat = GUID::zeroed();
        assert_eq!(read(&wave), None);
    }
}
