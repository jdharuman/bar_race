//! Top-10 countdown Short (9:16): the ten biggest rows of pillars.csv, revealed one at
//! a time from #10 to #1, each with its picture, name and value; the ranks already
//! shown stack up underneath. #1 gets a beat of suspense before it lands.
//! Input: pillars.csv (the same file as the pillar walk) with `style = "countdown"`.

use crate::draw::{fill_path, fit_picture, hex, initials, rounded_rect, with_alpha};
use crate::fmt::format_value;
use crate::pillars::Pillar;
use crate::quiz::{background, ease_out_back, smooth, stroke};
use crate::sound::Sfx;
use crate::text::{Align, Text};
use anyhow::{bail, Result};
use std::path::{Path, PathBuf};
use tiny_skia::{Color, FillRule, Mask, Pixmap, PixmapPaint, Transform};

pub const MAX_ITEMS: usize = 10;
pub const MIN_ITEMS: usize = 5;
/// The result holds this long at the end (with the follow line).
const END_S: f64 = 3.0;
/// #1 gets this many times a normal item's time; the first part of it is suspense.
const FIRST_WEIGHT: f64 = 1.7;
const SUSPENSE: f64 = 0.4;
const HOOK_S: f64 = 2.6;
const ACCENT: &str = "#00e5ff";
const GOLD: &str = "#facc15";
const PINK: &str = "#ff2bd6";
const CARD: &str = "#1b2250";

/// The rows to show, in show order: rank `n` first, rank 1 last. Ranked by value.
pub fn ranked(mut rows: Vec<Pillar>) -> Vec<Pillar> {
    rows.sort_by(|a, b| b.value.total_cmp(&a.value)); // stable: ties keep file order
    rows.truncate(MAX_ITEMS);
    rows.reverse();
    rows
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CPhase {
    /// Item `i` (0 = lowest rank shown) has been on screen for `t` seconds.
    Show { i: usize, t: f64 },
    /// Waiting for #1: `t` seconds in, `left` seconds until it lands.
    Suspense { t: f64, left: f64 },
    /// #1 landed `t` seconds ago (includes the final hold).
    Winner { t: f64 },
}

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub n: usize,
    pub unit: f64,
    pub total: f64,
}

impl Timing {
    pub fn new(n: usize, total: f64) -> Timing {
        let unit = (total - END_S).max(1.0) / ((n.max(1) - 1) as f64 + FIRST_WEIGHT);
        Timing { n: n.max(1), unit, total }
    }

    /// Second at which #1 is revealed.
    pub fn winner_at(&self) -> f64 {
        (self.n - 1) as f64 * self.unit + SUSPENSE * FIRST_WEIGHT * self.unit
    }

    pub fn phase_at(&self, sec: f64) -> CPhase {
        let before = (self.n - 1) as f64 * self.unit;
        if sec < before {
            let i = (sec / self.unit) as usize;
            return CPhase::Show { i, t: sec - i as f64 * self.unit };
        }
        if sec < self.winner_at() {
            return CPhase::Suspense { t: sec - before, left: self.winner_at() - sec };
        }
        CPhase::Winner { t: sec - self.winner_at() }
    }
}

pub struct CountdownPainter {
    w: f32,
    h: f32,
    text: Text,
    cfg: crate::config::VideoConfig,
    channel: String,
    hook: String,
    rows: Vec<Pillar>,
    photos: Vec<Option<Pixmap>>,
    bg: Pixmap,
    /// Strings drawn by the last `paint` (tests).
    pub last_strings: Vec<String>,
}

/// Picture box (x, y, w, h): 4:5, centred.
fn photo_box(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let pw = 0.40 * w;
    ((w - pw) / 2.0, 0.16 * h, pw, pw * 1.25)
}

fn load_photo(path: &Path, pw: u32, ph: u32) -> Result<Pixmap> {
    let img = fit_picture(&image::open(path)?, pw, ph, 0.84);
    let mut raw = Pixmap::new(pw, ph).unwrap();
    for (dst, src) in raw.pixels_mut().iter_mut().zip(img.pixels()) {
        let [r, g, b, a] = src.0;
        let pre = |c: u8| ((c as u16 * a as u16 + 127) / 255) as u8;
        *dst = tiny_skia::PremultipliedColorU8::from_rgba(pre(r), pre(g), pre(b), a).unwrap();
    }
    let mut mask = Mask::new(pw, ph).unwrap();
    if let Some(p) = rounded_rect(0.0, 0.0, pw as f32, ph as f32, pw as f32 * 0.06) {
        mask.fill_path(&p, FillRule::Winding, true, Transform::identity());
    }
    let mut out = Pixmap::new(pw, ph).unwrap();
    out.draw_pixmap(0, 0, raw.as_ref(), &PixmapPaint::default(), Transform::identity(), Some(&mask));
    Ok(out)
}

impl CountdownPainter {
    pub fn new(w: u32, h: u32, cfg: &crate::config::VideoConfig, channel: &str, rows: Vec<Pillar>) -> CountdownPainter {
        let (_, _, pw, ph) = photo_box(w as f32, h as f32);
        let photos = rows
            .iter()
            .map(|r| {
                let path = r.image.as_ref()?;
                match load_photo(path, pw.round() as u32, ph.round() as u32) {
                    Ok(pm) => Some(pm),
                    Err(e) => {
                        eprintln!("warning: image {}: {e:#}; using initials", path.display());
                        None
                    }
                }
            })
            .collect();
        let hook = if cfg.hook.trim().is_empty() { "Can you guess #1?".to_string() } else { cfg.hook.trim().to_string() };
        CountdownPainter {
            w: w as f32,
            h: h as f32,
            text: Text::new(),
            cfg: cfg.clone(),
            channel: channel.to_string(),
            hook,
            rows,
            photos,
            bg: background(w, h),
            last_strings: Vec::new(),
        }
    }

    fn fit(&mut self, s: &str, size: f32, bold: bool, max_w: f32) -> f32 {
        let w = self.text.measure(s, size, bold);
        if w > max_w { (size * max_w / w).max(4.0) } else { size }
    }

    #[allow(clippy::too_many_arguments)]
    fn txt(&mut self, pm: &mut Pixmap, s: &str, x: f32, y: f32, size: f32, bold: bool, c: Color, align: Align) {
        if s.is_empty() || size < 4.0 {
            return;
        }
        self.text.draw(pm, s, x, y, size, bold, c, align);
        self.last_strings.push(s.to_string());
    }

    fn rank_of(&self, i: usize) -> usize {
        self.rows.len() - i
    }

    fn value(&self, i: usize) -> String {
        let mut v = format_value(self.rows[i].value, &self.cfg.unit_prefix, &self.cfg.unit_suffix, self.cfg.number_style);
        if self.rows[i].estimated {
            v.push('*');
        }
        v
    }

    fn pill(&mut self, pm: &mut Pixmap, s: &str, cy: f32, size: f32, color: &str, a: f32, scale: f32) {
        let size = self.fit(s, size, true, 0.86 * self.w - size * 1.6) * scale.max(0.05);
        let tw = self.text.measure(s, size, true);
        let (pw, ph) = (tw + size * 1.6, size * 1.9);
        if let Some(p) = rounded_rect((self.w - pw) / 2.0, cy - ph / 2.0, pw, ph, ph / 2.0) {
            fill_path(pm, &p, with_alpha(hex(color), a));
        }
        self.txt(pm, s, self.w / 2.0, cy, size, true, with_alpha(hex("#0a0f2c"), a), Align::Center);
    }

    fn paint_header(&mut self, pm: &mut Pixmap) {
        let (w, h) = (self.w, self.h);
        let head = self.cfg.title.to_uppercase();
        let s = self.fit(&head, 0.062 * w, true, 0.9 * w);
        self.txt(pm, &head, w / 2.0, 0.07 * h, s, true, hex(ACCENT), Align::Center);
        let sub = self.cfg.subtitle.clone();
        let s = self.fit(&sub, 0.032 * w, false, 0.88 * w);
        self.txt(pm, &sub, w / 2.0, 0.112 * h, s, false, with_alpha(Color::WHITE, 0.75), Align::Center);
    }

    /// The big card of item `i`, `t` seconds after it appeared.
    fn paint_item(&mut self, pm: &mut Pixmap, i: usize, t: f64) {
        let (w, h) = (self.w, self.h);
        let row = self.rows[i].clone();
        let rank = self.rank_of(i);
        let a = smooth(t / 0.3);
        let pop = 0.9 + 0.1 * ease_out_back(t / 0.4);
        let (bx, by, bw, bh) = photo_box(w, h);
        let (pw, ph) = (bw * pop, bh * pop);
        let (px, py) = (bx + (bw - pw) / 2.0, by + (bh - ph) / 2.0);
        let edge = if rank == 1 { GOLD } else { ACCENT };
        if let Some(p) = rounded_rect(px + 0.012 * w, py + 0.016 * w, pw, ph, pw * 0.06) {
            fill_path(pm, &p, with_alpha(Color::BLACK, 0.35 * a));
        }
        match self.photos[i].as_ref() {
            Some(img) => {
                let paint = PixmapPaint { opacity: a, quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
                pm.draw_pixmap(0, 0, img.as_ref(), &paint, Transform::from_row(pop, 0.0, 0.0, pop, px, py), None);
            }
            None => {
                if let Some(p) = rounded_rect(px, py, pw, ph, pw * 0.06) {
                    fill_path(pm, &p, with_alpha(hex(CARD), a));
                }
                let ini = initials(&row.name);
                self.txt(pm, &ini, w / 2.0, by + bh / 2.0, bw * 0.34, true, with_alpha(Color::WHITE, 0.85 * a), Align::Center);
            }
        }
        if let Some(p) = rounded_rect(px, py, pw, ph, pw * 0.06) {
            stroke(pm, &p, with_alpha(hex(edge), 0.9 * a), 0.006 * w);
        }
        // rank badge on the picture's top-left corner
        let r = 0.085 * w * ease_out_back(t / 0.35).max(0.05);
        let (cx, cy) = (bx + 0.01 * w, by + 0.01 * w);
        if let Some(p) = tiny_skia::PathBuilder::from_circle(cx, cy, r) {
            fill_path(pm, &p, with_alpha(hex(edge), a));
        }
        let label = format!("#{rank}");
        let s = self.fit(&label, r * 0.95, true, r * 1.6);
        self.txt(pm, &label, cx, cy, s, true, with_alpha(hex("#0a0f2c"), a), Align::Center);
        // name, value, where/what
        let below = by + bh;
        let a2 = smooth((t - 0.15) / 0.3);
        let s = self.fit(&row.name, 0.068 * w, true, 0.88 * w);
        self.txt(pm, &row.name, w / 2.0, below + 0.035 * h, s, true, with_alpha(Color::WHITE, a2), Align::Center);
        let value = self.value(i);
        let grow = 1.0 + 0.12 * (1.0 - smooth((t - 0.3) / 0.35)) * smooth((t - 0.25) / 0.1);
        let s = self.fit(&value, 0.075 * w, true, 0.88 * w) * grow;
        self.txt(pm, &value, w / 2.0, below + 0.078 * h, s, true, with_alpha(hex(GOLD), smooth((t - 0.25) / 0.3)), Align::Center);
        let small = [row.label.as_str(), row.detail.as_str()].iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join("  ·  ");
        let s = self.fit(&small, 0.034 * w, false, 0.88 * w);
        self.txt(pm, &small, w / 2.0, below + 0.113 * h, s, false, with_alpha(Color::WHITE, 0.75 * a2), Align::Center);
    }

    /// Ranks already shown, newest on top; `fresh` (0..1) slides the newest row in.
    fn paint_list(&mut self, pm: &mut Pixmap, shown: usize, fresh: f32) {
        let (w, h) = (self.w, self.h);
        // from under the big card down to YouTube's own overlay (bottom ~18%)
        let (x0, x1, y0, rh) = (0.07 * w, 0.93 * w, 0.585 * h, 0.026 * h);
        for (k, i) in (0..shown).rev().enumerate() {
            let slide = if k == 0 { fresh } else { 1.0 };
            // older rows move one place down while the newest fades in on top
            let y = y0 + (k as f32 + 0.5 - if k == 0 { 0.0 } else { 1.0 - fresh }) * rh;
            let a = 0.9 * slide;
            if let Some(p) = rounded_rect(x0, y - rh * 0.44, x1 - x0, rh * 0.88, rh * 0.3) {
                fill_path(pm, &p, with_alpha(hex(CARD), 0.75 * slide));
            }
            let rank = format!("#{}", self.rank_of(i));
            let size = rh * 0.6;
            self.txt(pm, &rank, x0 + 0.02 * w, y, size, true, with_alpha(hex(ACCENT), a), Align::Left);
            let value = self.value(i);
            let vw = self.text.measure(&value, size, true);
            self.txt(pm, &value, x1 - 0.02 * w, y, size, true, with_alpha(hex(GOLD), a), Align::Right);
            let name = self.rows[i].name.clone();
            let room = x1 - x0 - 0.17 * w - vw;
            let s = self.fit(&name, size, true, room);
            self.txt(pm, &name, x0 + 0.125 * w, y, s, true, with_alpha(Color::WHITE, a), Align::Left);
        }
    }

    fn paint_suspense(&mut self, pm: &mut Pixmap, t: f64, left: f64) {
        let (w, h) = (self.w, self.h);
        let (bx, by, bw, bh) = photo_box(w, h);
        let a = smooth(t / 0.25);
        let beat = 1.0 + 0.03 * ((t * 9.0).sin() as f32) * (1.0 - smooth(left / 0.2)).max(0.3);
        let (pw, ph) = (bw * beat, bh * beat);
        if let Some(p) = rounded_rect(bx + (bw - pw) / 2.0, by + (bh - ph) / 2.0, pw, ph, pw * 0.06) {
            fill_path(pm, &p, with_alpha(hex(CARD), 0.9 * a));
            stroke(pm, &p, with_alpha(hex(GOLD), 0.9 * a), 0.008 * w);
        }
        self.txt(pm, "?", w / 2.0, by + bh / 2.0, bw * 0.6 * beat, true, with_alpha(hex(GOLD), a), Align::Center);
        self.txt(pm, "And #1 is…", w / 2.0, by + bh + 0.05 * h, 0.075 * w, true, with_alpha(Color::WHITE, a), Align::Center);
    }

    /// Paint the frame at `sec` seconds.
    pub fn paint(&mut self, pm: &mut Pixmap, tm: &Timing, sec: f64) {
        self.last_strings.clear();
        pm.draw_pixmap(0, 0, self.bg.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        self.paint_header(pm);
        let n = self.rows.len();
        match tm.phase_at(sec) {
            CPhase::Show { i, t } => {
                self.paint_list(pm, i, smooth(t / 0.35));
                self.paint_item(pm, i, t);
            }
            CPhase::Suspense { t, left } => {
                self.paint_list(pm, n - 1, smooth(t / 0.35));
                self.paint_suspense(pm, t, left);
            }
            CPhase::Winner { t } => {
                self.paint_list(pm, n - 1, 1.0);
                // white flash as #1 lands
                let flash = (1.0 - t as f32 / 0.35).max(0.0) * 0.5;
                if flash > 0.0 {
                    if let Some(p) = rounded_rect(0.0, 0.0, self.w, self.h, 0.0) {
                        fill_path(pm, &p, with_alpha(Color::WHITE, flash));
                    }
                }
                self.paint_item(pm, n - 1, t);
                let left = tm.total - sec;
                if left < 2.0 {
                    let line = if self.channel.is_empty() { "Follow for tomorrow's ranking".to_string() } else { format!("Follow {} · new ranking tomorrow", self.channel) };
                    self.pill(pm, &line, 0.112 * self.h, 0.037 * self.w, ACCENT, 1.0, ease_out_back((2.0 - left) / 0.2));
                }
            }
        }
        if sec < HOOK_S && n > 2 {
            let a = smooth((HOOK_S - sec) / 0.35);
            let hook = self.hook.clone();
            self.pill(pm, &hook, 0.75 * self.h, 0.064 * self.w, PINK, a, ease_out_back(sec / 0.35));
        }
    }
}

/// Render out/short.mp4 for a countdown folder. Countdowns are Shorts only.
pub fn render(dir: &Path, cfg: &crate::config::VideoConfig, preview: bool, audio: impl FnOnce(f64) -> Result<Option<crate::encode::AudioSpec>>) -> Result<PathBuf> {
    let rows = ranked(crate::pillars::load(dir)?);
    if rows.len() < MIN_ITEMS {
        bail!("a countdown needs at least {MIN_ITEMS} rows in pillars.csv (got {})", rows.len());
    }
    let ch = crate::config::ChannelConfig::load_or_default(Path::new("channel.toml"))?;
    let (scale, fps) = if preview { (0.5, 30) } else { (1.0, 60) };
    let (w, h) = ((1080.0 * scale) as u32, (1920.0 * scale) as u32);
    let tm = Timing::new(rows.len(), cfg.short_seconds);
    let mut painter = CountdownPainter::new(w, h, cfg, &ch.name, rows);
    let out_dir = dir.join("out");
    std::fs::create_dir_all(&out_dir)?;
    let out = out_dir.join("short.mp4");
    let mut enc = crate::encode::Encoder::start(&out, w, h, fps, audio(tm.total)?)?;
    let mut pm = Pixmap::new(w, h).unwrap();
    let total = (tm.total * fps as f64).round() as usize;
    let mut prev: Option<CPhase> = None;
    for f in 0..total {
        let sec = f as f64 / fps as f64;
        let phase = tm.phase_at(sec);
        match (prev, phase) {
            (None, _) => enc.cue(Sfx::Boom),
            (Some(CPhase::Show { i: a, .. }), CPhase::Show { i: b, .. }) if a != b => {
                enc.cue(Sfx::Whoosh);
                enc.cue(Sfx::Pop);
            }
            (Some(CPhase::Show { .. }), CPhase::Suspense { .. }) => {
                enc.cue(Sfx::Whoosh);
                enc.cue_at(tm.winner_at() - 2.1, Sfx::Riser);
            }
            (Some(CPhase::Suspense { .. }), CPhase::Winner { .. }) => {
                enc.cue(Sfx::Boom);
                enc.cue(Sfx::Ding);
            }
            _ => {}
        }
        prev = Some(phase);
        painter.paint(&mut pm, &tm, sec);
        enc.write_frame(pm.data())?;
        if total >= 10 && f % (total / 10) == 0 {
            eprintln!("short.mp4: {}%", f * 100 / total);
        }
    }
    enc.finish()?;
    eprintln!("wrote {}", out.display());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(n: usize) -> Vec<Pillar> {
        (0..n)
            .map(|i| Pillar {
                label: format!("Land {i}"),
                name: format!("Item {i}"),
                value: (i * 37 % 23) as f64 + i as f64 / 100.0,
                detail: String::new(),
                image: None,
                source: String::new(),
                estimated: false,
            })
            .collect()
    }

    #[test]
    fn top_ten_by_value_lowest_first() {
        let r = ranked(rows(15));
        assert_eq!(r.len(), 10);
        assert!(r.windows(2).all(|w| w[0].value <= w[1].value));
        let max = rows(15).iter().map(|p| p.value).fold(0.0, f64::max);
        assert_eq!(r.last().unwrap().value, max);
    }

    #[test]
    fn timing_covers_the_video_and_gives_number_one_more_time() {
        let tm = Timing::new(10, 38.0);
        assert!(matches!(tm.phase_at(0.0), CPhase::Show { i: 0, .. }));
        assert!(matches!(tm.phase_at(tm.unit * 8.5), CPhase::Show { i: 8, .. }));
        assert!(matches!(tm.phase_at(tm.unit * 9.0 + 0.01), CPhase::Suspense { .. }));
        assert!(matches!(tm.phase_at(tm.winner_at() + 0.01), CPhase::Winner { .. }));
        assert!(tm.winner_at() < 38.0 - END_S);
        assert!(38.0 - tm.winner_at() > tm.unit, "#1 stays longer than any other rank");
    }

    #[test]
    fn frames_show_rank_name_and_value_and_hide_number_one_until_it_lands() {
        let cfg = crate::config::VideoConfig { title: "Tallest".into(), unit_suffix: " m".into(), ..Default::default() };
        let r = ranked(rows(12));
        let winner = r.last().unwrap().name.clone();
        let tm = Timing::new(r.len(), cfg.short_seconds);
        let mut p = CountdownPainter::new(270, 480, &cfg, "Chan", r);
        let mut pm = Pixmap::new(270, 480).unwrap();
        p.paint(&mut pm, &tm, 1.0);
        assert!(p.last_strings.iter().any(|s| s == "#10") && p.last_strings.iter().any(|s| s == "Can you guess #1?"));
        assert!(p.last_strings.iter().any(|s| s.ends_with(" m")));
        p.paint(&mut pm, &tm, tm.winner_at() - 0.2);
        assert!(p.last_strings.iter().any(|s| s == "And #1 is…") && !p.last_strings.contains(&winner));
        p.paint(&mut pm, &tm, tm.total - 0.5);
        assert!(p.last_strings.contains(&winner) && p.last_strings.iter().any(|s| s == "#1"));
        assert!(p.last_strings.iter().any(|s| s.starts_with("Follow Chan")));
        assert_eq!(p.last_strings.iter().filter(|s| s.starts_with('#')).count(), 10);
    }
}
