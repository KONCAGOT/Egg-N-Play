//! What the start card shows at each moment: the egg that hatches and the letters of the credit, which jump into place one by one.
use crate::win::Sheet;

const FIRST: i64 = 120; const NEXT: i64 = 32; const LEAP: i64 = 420; const BOUNCE: i64 = 170; const AGAIN: i64 = 2400; const HOP: i64 = 280;

/// One letter: the picture has them side by side, and each goes to its own place on the card.
pub struct Letter { x: i32, w: i32, at: (i32, i32) }
pub struct Credit { pub letters: Vec<Letter>, pub pixels: Vec<u8>, pub width: i32, pub height: i32 }
impl Credit {
    pub fn new(places: &str, pixels: Vec<u8>, width: u32, height: u32) -> Self {
        let letters = serde_json::from_str::<Vec<[i32; 4]>>(places).unwrap_or_default().into_iter().map(|[x, w, dx, dy]| Letter { x, w, at: (dx, dy) }).collect();
        Self { letters, pixels, width: width as i32, height: height as i32 }
    }
}
/// How far below its place letter `i` of `n` is after `t` milliseconds. None: it has not come out yet.
/// It leaps from under the card, goes past its place, lands and bounces. Later a wave goes through all of them.
fn leap(i: usize, n: usize, t: i64) -> Option<i32> {
    let (i, n) = (i as i64, n as i64); let since = t - FIRST - i * NEXT;
    if since < 0 { return None; }
    let y = if since < LEAP { let p = since as f64 / LEAP as f64; 189.0 * p * p - 249.0 * p + 60.0 }
        else if since < LEAP + BOUNCE { let p = (since - LEAP) as f64 / BOUNCE as f64; -28.0 * p * (1.0 - p) }
        else {
            let wave = t - (FIRST + n * NEXT + LEAP + BOUNCE + 250); let p = (wave.rem_euclid(AGAIN) - i * NEXT) as f64 / HOP as f64;
            if wave >= 0 && (0.0..1.0).contains(&p) { -44.0 * p * (1.0 - p) } else { 0.0 }
        };
    // Always in steps of two, like the rest of the drawing.
    Some((y / 2.0).round() as i32 * 2)
}

pub struct Card { pub w: i32, pub h: i32, pub back: Vec<u8>, pub sheet: Sheet, pub scale: i32, pub at: (i32, i32), pub credit: Credit }
impl Card {
    /// Blue, green, red: the order that Windows wants.
    fn put(&self, out: &mut [u8], x: i32, y: i32, rgba: &[u8]) {
        // The frame of the card is never covered.
        if rgba[3] > 127 && x >= 3 && y >= 3 && x < self.w - 3 && y < self.h - 3 { let o = ((y * self.w + x) * 4) as usize; out[o..o + 4].copy_from_slice(&[rgba[2], rgba[1], rgba[0], 255]); }
    }
    /// Without a time everything is in its place.
    pub fn paint(&self, out: &mut [u8], frame: usize, t: Option<i64>) {
        out.copy_from_slice(&self.back);
        let c = &self.credit;
        for (i, l) in c.letters.iter().enumerate() {
            let Some(dy) = t.map_or(Some(0), |t| leap(i, c.letters.len(), t)) else { continue };
            for y in 0..c.height { for x in 0..l.w { let a = ((y * c.width + l.x + x) * 4) as usize; if let Some(p) = c.pixels.get(a..a + 4) { self.put(out, l.at.0 + x, l.at.1 + y + dy, p); } } }
        }
        let Some(f) = self.sheet.frames.get(frame) else { return }; let (n, z) = (self.sheet.size as i32, self.scale);
        for y in 0..n * z { for x in 0..n * z { let a = ((y / z * n + x / z) * 4) as usize; self.put(out, self.at.0 + x, self.at.1 + y, &f[a..a + 4]); } }
    }
}
/// The card of this app. `name` is the picture with the name of the app.
pub fn card(name: &[u8]) -> Option<Card> {
    let (back, letters) = (tauri::image::Image::from_bytes(name).ok()?, tauri::image::Image::from_bytes(include_bytes!("../../assets/firma.png")).ok()?);
    Some(Card {
        w: back.width() as i32, h: back.height() as i32, back: back.rgba().chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect(), sheet: crate::app::sheet(include_bytes!("../../assets/inicio.png"), 96), scale: 2, at: (84, 24),
        credit: Credit::new(include_str!("../../assets/firma.json"), letters.rgba().to_vec(), letters.width(), letters.height()),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    const SHOWN: u64 = crate::app::HATCH.as_millis() as u64;
    #[test]
    fn every_letter_jumps_in_and_stays() {
        let n = "ProducedbyKONCAGOTSTUDIOS".len(); let c = card(include_bytes!("../../assets/inicio-fondo.png")).unwrap();
        assert_eq!(c.credit.letters.len(), n);
        for i in 0..n {
            let path: Vec<_> = (0..6000).filter_map(|t| leap(i, n, t)).collect();
            assert_eq!(path[0], 60, "it comes from under the card"); assert!(path.iter().min().unwrap() <= &-20 && path.iter().all(|y| y % 2 == 0));
            assert_eq!(leap(i, n, SHOWN as i64 - 600), Some(0), "all of them can be read for a while");
        }
        let (mut a, mut b) = (c.back.clone(), c.back.clone());
        c.paint(&mut a, 0, None); c.paint(&mut b, 0, Some(SHOWN as i64 - 600)); assert!(a == b);
        c.paint(&mut b, 0, Some(0)); assert!(a != b);
        // To look at it: the frames as raw pixels, 25 a second.
        if let Ok(dir) = std::env::var("EGG_CARD") {
            let meta = include_str!("../../assets/inicio.json"); let hatch = crate::app::sequence(meta, "hatch"); let dance = crate::app::sequence(meta, "dance"); let mut out = vec![];
            for t in (0..6000).step_by(40) { let mut left = t as u32; let f = hatch.iter().chain(dance.iter().cycle()).find(|s| if left < s.1 { true } else { left -= s.1; false }).unwrap().0; c.paint(&mut b, f, Some(t)); out.extend_from_slice(&b); }
            std::fs::write(format!("{dir}/card.raw"), out).unwrap();
        }
    }
}
