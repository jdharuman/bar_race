//! The sound track, synthesised from the fight's events: no sample files.

use super::sim::{Event, Sound};
use anyhow::{Context, Result};
use std::f32::consts::TAU;
use std::path::Path;

pub const RATE: u32 = 44_100;
/// Major pentatonic steps in semitones; bounces climb it and start over.
const PENTATONIC: [i32; 5] = [0, 2, 4, 7, 9];
const CLIMB: usize = 15;

fn note(step: usize) -> f32 {
    let semis = PENTATONIC[step % 5] + 12 * (step / 5) as i32;
    261.63 * 2f32.powf(semis as f32 / 12.0)
}

fn triangle(phase: f32) -> f32 {
    4.0 * (phase - (phase + 0.5).floor()).abs() - 1.0
}

/// Cheap repeatable noise in -1..1.
fn noise(i: u32) -> f32 {
    let mut x = i.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    x = ((x >> ((x >> 28) + 4)) ^ x).wrapping_mul(277_803_737);
    ((x >> 22) ^ x) as f32 / u32::MAX as f32 * 2.0 - 1.0
}

/// One sound as mono samples.
fn voice(sound: Sound, nth: usize) -> Vec<f32> {
    let sr = RATE as f32;
    let make = |secs: f32, f: &dyn Fn(f32, u32) -> f32| (0..(secs * sr) as u32).map(|i| f(i as f32 / sr, i)).collect::<Vec<f32>>();
    match sound {
        Sound::Bounce => {
            let hz = note(nth % CLIMB);
            make(0.22, &|t, _| (0.6 * (TAU * hz * t).sin() + 0.4 * triangle(hz * t)) * (-18.0 * t).exp() * (t * 600.0).min(1.0) * 0.5)
        }
        Sound::Cut => make(0.07, &|t, i| {
            let click = (TAU * 4200.0 * t).sin() * (-90.0 * t).exp();
            // high-passed noise: the difference of neighbouring samples
            let hiss = (noise(i + nth as u32 * 7919) - noise(i + 1 + nth as u32 * 7919)) * 0.5 * (-60.0 * t).exp();
            (0.5 * click + 0.6 * hiss) * 0.45
        }),
        Sound::Boom => make(1.1, &|t, i| {
            // pitch falls from about 110 Hz to 38 Hz
            let phase = 38.0 * t + (72.0 / 9.0) * (1.0 - (-9.0 * t).exp());
            let body = (TAU * phase).sin() * (-3.6 * t).exp();
            let crack = noise(i) * (-22.0 * t).exp();
            (0.9 * body + 0.45 * crack).tanh()
        }),
        Sound::Win => make(1.6, &|t, _| {
            // rising arpeggio C–E–G–C
            let mut s = 0.0;
            for (k, semis) in [0, 4, 7, 12].iter().enumerate() {
                let start = k as f32 * 0.11;
                if t >= start {
                    let (u, hz) = (t - start, 523.25 * 2f32.powf(*semis as f32 / 12.0));
                    s += ((TAU * hz * u).sin() + 0.3 * (TAU * 2.0 * hz * u).sin()) * (-3.2 * u).exp() * (u * 300.0).min(1.0);
                }
            }
            s * 0.28
        }),
    }
}

/// Stereo samples (left, right) for `seconds` of video.
pub fn mix(events: &[Event], seconds: f32) -> Vec<(f32, f32)> {
    let mut out = vec![(0.0f32, 0.0f32); (seconds * RATE as f32).ceil() as usize + 1];
    let mut count = [0usize; 4];
    for e in events {
        let k = match e.sound {
            Sound::Bounce => 0,
            Sound::Cut => 1,
            Sound::Boom => 2,
            Sound::Win => 3,
        };
        let v = voice(e.sound, count[k]);
        count[k] += 1;
        // equal-power pan, kept near the middle
        let p = 0.5 + (e.pan - 0.5) * 0.6;
        let (l, r) = ((1.0 - p).sqrt(), p.sqrt());
        let at = (e.t * RATE as f32) as usize;
        for (i, s) in v.iter().enumerate() {
            if let Some(o) = out.get_mut(at + i) {
                o.0 += s * l;
                o.1 += s * r;
            }
        }
    }
    // many sounds at once must not clip: soft limit
    for o in &mut out {
        *o = ((o.0 * 0.9).tanh(), (o.1 * 0.9).tanh());
    }
    out
}

/// 16-bit stereo WAV (the 44-byte header is simple enough to write by hand).
pub fn write_wav(path: &Path, samples: &[(f32, f32)]) -> Result<()> {
    let data = samples.len() as u32 * 4;
    let mut b = Vec::with_capacity(44 + data as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&2u16.to_le_bytes()); // stereo
    b.extend_from_slice(&RATE.to_le_bytes());
    b.extend_from_slice(&(RATE * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for (l, r) in samples {
        b.extend_from_slice(&((l.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        b.extend_from_slice(&((r.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, b).with_context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounces_climb_the_pentatonic_scale() {
        assert!((note(0) - 261.63).abs() < 0.01);
        assert!((note(5) - 523.26).abs() < 0.1, "an octave up after five steps");
        assert!((0..CLIMB - 1).all(|i| note(i + 1) > note(i)));
    }

    #[test]
    fn sounds_land_at_their_time_and_never_clip() {
        let ev = |t, sound| Event { t, sound, pan: 0.5 };
        let mut events = vec![ev(1.0, Sound::Boom)];
        events.extend((0..40).map(|_| ev(2.0, Sound::Bounce)));
        let m = mix(&events, 4.0);
        assert_eq!(m.len(), 4 * RATE as usize + 1);
        let peak = |a: f32, b: f32| m[(a * RATE as f32) as usize..(b * RATE as f32) as usize].iter().fold(0.0f32, |p, s| p.max(s.0.abs()));
        assert_eq!(peak(0.0, 0.99), 0.0);
        assert!(peak(1.0, 1.3) > 0.2);
        assert!(peak(2.0, 2.2) > 0.5 && peak(2.0, 2.2) <= 1.0);
    }
}
