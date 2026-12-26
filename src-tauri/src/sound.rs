//! The farm's sounds while there is no page to play them. Same notes as ui/renderer/sound.ts, mixed into a small WAV in memory.
use std::f64::consts::TAU;
#[derive(Clone, Copy)]
enum Wave { Square, Triangle, Sine, Noise }
use Wave::{Noise, Sine, Square, Triangle};
/// wave, frequency, start, length, loudness, frequency to slide to
type Note = (Wave, f64, f64, f64, f64, Option<f64>);
const RATE: f64 = 44_100.0;
fn notes(name: &str) -> &'static [Note] {
    match name {
        "start" => &[(Triangle, 261.63, 0.0, 0.09, 0.4, None), (Triangle, 329.63, 0.09, 0.09, 0.4, None), (Triangle, 392.0, 0.18, 0.09, 0.4, None), (Triangle, 523.25, 0.27, 0.16, 0.4, None)],
        "online" => &[(Square, 783.99, 0.0, 0.09, 0.13, None), (Square, 1046.5, 0.1, 0.09, 0.13, None), (Square, 1174.66, 0.2, 0.09, 0.13, None), (Square, 1318.5, 0.3, 0.26, 0.13, None), (Triangle, 523.25, 0.0, 0.28, 0.32, None), (Triangle, 392.0, 0.3, 0.3, 0.32, None), (Sine, 2300.0, 0.66, 0.05, 0.22, Some(3100.0)), (Sine, 2500.0, 0.75, 0.07, 0.22, Some(3400.0))],
        "stop" => &[(Triangle, 392.0, 0.0, 0.1, 0.36, None), (Triangle, 329.63, 0.1, 0.1, 0.36, None), (Triangle, 261.63, 0.2, 0.22, 0.36, None)],
        "crash" => &[(Noise, 420.0, 0.0, 0.3, 0.36, None), (Square, 220.0, 0.02, 0.14, 0.15, Some(160.0)), (Square, 165.0, 0.18, 0.3, 0.15, Some(90.0))],
        "join" => &[(Square, 523.25, 0.0, 0.06, 0.13, None), (Square, 659.26, 0.07, 0.06, 0.13, None), (Square, 783.99, 0.14, 0.12, 0.13, None)],
        "leave" => &[(Square, 783.99, 0.0, 0.06, 0.11, None), (Square, 659.26, 0.07, 0.06, 0.11, None), (Square, 523.25, 0.14, 0.12, 0.11, None)],
        "ok" => &[(Square, 659.26, 0.0, 0.07, 0.14, None), (Square, 880.0, 0.075, 0.13, 0.14, None), (Triangle, 440.0, 0.075, 0.18, 0.3, None)],
        "error" => &[(Square, 196.0, 0.0, 0.12, 0.17, None), (Square, 147.0, 0.13, 0.22, 0.17, None), (Triangle, 98.0, 0.13, 0.24, 0.35, None)],
        _ => &[],
    }
}
/// Mono 16-bit WAV.
pub fn wav(name: &str, volume: f64) -> Vec<u8> {
    let list = notes(name); let len = list.iter().map(|n| n.2 + n.3).fold(0.0, f64::max) + 0.03;
    let mut mix = vec![0f64; (len * RATE) as usize];
    for &(wave, f0, start, dur, loud, to) in list {
        let (mut phase, mut seed, mut low, mut band) = (0f64, 1u64, 0f64, 0f64); let from = (start * RATE) as usize;
        for (i, out) in mix.iter_mut().enumerate().skip(from).take((dur * RATE) as usize) {
            let t = (i - from) as f64 / RATE; let f = to.map_or(f0, |to| f0 * (to / f0).powf(t / dur)); phase = (phase + f / RATE).fract();
            let x = match wave {
                // Few harmonics instead of a hard edge, so it does not hiss.
                Square => (0..).map(|k| 2.0 * f64::from(k) + 1.0).take_while(|h| h * f < 16_000.0).take(16).map(|h| (TAU * h * phase).sin() / h).sum::<f64>() * 1.27,
                Triangle => 1.0 - 4.0 * (phase - 0.5).abs(), Sine => (TAU * phase).sin(),
                Noise => { seed = seed * 16807 % 2_147_483_647; let n = seed as f64 / 2_147_483_647.0 * 2.0 - 1.0; let k = 2.0 * (std::f64::consts::PI * f / RATE).sin(); let high = n - low - band / 0.8; band += k * high; low += k * band; band }
            };
            let env = if t < 0.004 { t / 0.004 } else if t < dur * 0.55 { 1.0 } else { (0.0001 / loud).powf((t - dur * 0.55) / (dur * 0.45)) };
            *out += x * loud * env;
        }
    }
    let data: Vec<u8> = mix.iter().flat_map(|x| (((x * volume.clamp(0.0, 1.0)).clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
    let mut w = Vec::with_capacity(44 + data.len());
    w.extend_from_slice(b"RIFF"); w.extend_from_slice(&(36 + data.len() as u32).to_le_bytes()); w.extend_from_slice(b"WAVEfmt "); w.extend_from_slice(&16u32.to_le_bytes()); w.extend_from_slice(&1u16.to_le_bytes()); w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&(RATE as u32).to_le_bytes()); w.extend_from_slice(&(RATE as u32 * 2).to_le_bytes()); w.extend_from_slice(&2u16.to_le_bytes()); w.extend_from_slice(&16u16.to_le_bytes()); w.extend_from_slice(b"data"); w.extend_from_slice(&(data.len() as u32).to_le_bytes()); w.extend_from_slice(&data); w
}
pub fn play(name: &'static str, volume: f64) {
    if volume <= 0.0 { return; }
    // Its own thread, because the call returns when the sound ends.
    std::thread::spawn(move || crate::win::play_wav(&wav(name, volume)));
}
#[cfg(test)]
mod tests {
    #[test]
    fn heard_and_never_clipped() {
        for n in ["start", "online", "stop", "crash", "join", "leave", "ok", "error"] {
            let w = super::wav(n, 1.0); let s: Vec<i16> = w[44..].chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect(); let peak = s.iter().map(|x| x.unsigned_abs()).max().unwrap();
            assert!((2000..32000).contains(&peak), "{n} {peak}"); assert!(super::wav(n, 0.0)[44..].iter().all(|b| *b == 0)); assert_eq!(u32::from_le_bytes([w[40], w[41], w[42], w[43]]) as usize, w.len() - 44);
        }
    }
}
