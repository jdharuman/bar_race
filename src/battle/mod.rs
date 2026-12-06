//! Tether battle Short (style = "battle"): flag balls bounce in a round arena, each
//! tied to the wall by links. A ball's body cuts the others' links; a ball with no
//! link left is out; the last one wins. `battle.csv` names the balls, `[battle]` in
//! video.toml sets seed, speed and link counts. The fight is a physics game with a
//! random outcome: it says nothing about the real countries.

pub mod audio;
pub mod sim;

use crate::draw::{fill_path, hex, rounded_rect, with_alpha};
use crate::quiz::{ease_out_back, stroke};
use crate::text::{Align, Text};
use anyhow::{bail, Context, Result};
use sim::{anchor, Sim, CX, CY, R};
use std::path::{Path, PathBuf};
use tiny_skia::{Color, FillRule, Mask, PathBuilder, Pixmap, PixmapPaint, Transform};

pub const MIN_BALLS: usize = 2;
pub const MAX_BALLS: usize = 8;
const FPS_SIM: f32 = 60.0;
/// Shown on every frame of every battle.
const BG: &str = "#05070c";
const RING: &str = "#aab2c5";
const ACCENT: &str = "#22d3ee";
/// Scoreboard flag size.
const ICON: f32 = 82.0;
/// Centre line of the scoreboard flags.
const BOARD_Y: f32 = 1525.0;
pub const NOT_REAL: &str = "SIMULATION · NOT REAL";

#[derive(Debug, Clone)]
pub struct Fighter {
    pub name: String,
    pub image: Option<PathBuf>,
    pub color: Color,
}

/// Parse battle.csv (name,image,color) leniently: the fighters plus every problem found.
pub fn load(dir: &Path) -> Result<(Vec<Fighter>, Vec<String>)> {
    let path = dir.join("battle.csv");
    let mut rdr = csv::Reader::from_path(&path).with_context(|| format!("reading {}", path.display()))?;
    let headers = rdr.headers()?.clone();
    let col = |n: &str| headers.iter().position(|h| h.trim() == n);
    let mut errors = Vec::new();
    let (Some(name_c), Some(color_c)) = (col("name"), col("color")) else {
        return Ok((Vec::new(), vec!["battle.csv needs the columns name,image,color".into()]));
    };
    let image_c = col("image");
    let mut out: Vec<Fighter> = Vec::new();
    for (i, rec) in rdr.records().enumerate() {
        let (rec, line) = (rec?, i + 2);
        let get = |c: usize| rec.get(c).unwrap_or("").trim().to_string();
        let (name, color) = (get(name_c), get(color_c));
        if name.is_empty() {
            errors.push(format!("battle.csv line {line}: name is empty"));
            continue;
        }
        if out.iter().any(|f| f.name == name) {
            errors.push(format!("battle.csv line {line}: '{name}' is listed twice"));
        }
        if !(color.len() == 7 && color.starts_with('#') && color[1..].bytes().all(|b| b.is_ascii_hexdigit())) {
            errors.push(format!("battle.csv line {line}: color must look like #3b82f6 (got '{color}')"));
        }
        let image = image_c.map(get).filter(|s| !s.is_empty()).map(|s| dir.join(s));
        if let Some(p) = image.as_ref().filter(|p| !p.exists()) {
            errors.push(format!("battle.csv line {line}: image not found: {}", p.display()));
        }
        out.push(Fighter { name, image, color: hex(&color) });
    }
    if !(MIN_BALLS..=MAX_BALLS).contains(&out.len()) {
        errors.push(format!("battle.csv needs {MIN_BALLS}–{MAX_BALLS} rows (got {})", out.len()));
    }
    Ok((out, errors))
}

fn rgb(c: Color) -> [u8; 3] {
    let c = c.to_color_u8();
    [c.red(), c.green(), c.blue()]
}

fn col(c: [u8; 3], a: f32) -> Color {
    Color::from_rgba8(c[0], c[1], c[2], (a.clamp(0.0, 1.0) * 255.0) as u8)
}

/// The flag (or, without an image, the colour with the name's initials) as a
/// d×d ball: filled edge to edge and cut to a circle.
fn sprite(text: &mut Text, f: &Fighter, d: u32) -> Pixmap {
    let mut square = Pixmap::new(d, d).unwrap();
    let img = f.image.as_ref().and_then(|p| image::open(p).ok());
    match img {
        Some(img) => {
            let img = img.resize_to_fill(d, d, image::imageops::FilterType::Lanczos3).to_rgba8();
            for (dst, src) in square.pixels_mut().iter_mut().zip(img.pixels()) {
                let [r, g, b, a] = src.0;
                let pre = |c: u8| ((c as u16 * a as u16 + 127) / 255) as u8;
                *dst = tiny_skia::PremultipliedColorU8::from_rgba(pre(r), pre(g), pre(b), a).unwrap();
            }
        }
        None => {
            square.fill(f.color);
            let ini = crate::draw::initials(&f.name);
            text.draw(&mut square, &ini, d as f32 / 2.0, d as f32 / 2.0, d as f32 * 0.42, true, crate::draw::label_color_on(f.color), Align::Center);
        }
    }
    let r = d as f32 / 2.0;
    for y in 0..d {
        for x in 0..d {
            let (dx, dy) = ((x as f32 - r) / r, (y as f32 - r) / r);
            let rim = (dx * dx + dy * dy).min(1.0);
            // flat and clean: only a faint darkening at the lower right rim
            let shade = 1.0 - 0.14 * rim * (0.5 + 0.5 * ((dx + dy) * 0.7).clamp(-1.0, 1.0));
            let light = 0.0;
            let p = &mut square.pixels_mut()[(y * d + x) as usize];
            let ch = |c: u8| ((c as f32 * shade) + 255.0 * light).min(p.alpha() as f32) as u8;
            *p = tiny_skia::PremultipliedColorU8::from_rgba(ch(p.red()), ch(p.green()), ch(p.blue()), p.alpha()).unwrap();
        }
    }
    let mut mask = Mask::new(d, d).unwrap();
    mask.fill_path(&PathBuilder::from_circle(r, r, r).unwrap(), FillRule::Winding, true, Transform::identity());
    let mut out = Pixmap::new(d, d).unwrap();
    out.draw_pixmap(0, 0, square.as_ref(), &PixmapPaint::default(), Transform::identity(), Some(&mask));
    out
}

pub struct BattlePainter {
    /// Pixels per simulation unit (1.0 = 1080x1920).
    s: f32,
    text: Text,
    fighters: Vec<Fighter>,
    colors: Vec<[u8; 3]>,
    balls: Vec<Pixmap>,
    icons: Vec<Pixmap>,
    big: Vec<Pixmap>,
    backdrop: Pixmap,
    title: String,
    /// Second title line, in the accent colour.
    title2: String,
    rules: String,
    channel: String,
    /// Strings drawn by the last `paint` call (tests).
    pub last_strings: Vec<String>,
}

impl BattlePainter {
    pub fn new(w: u32, h: u32, title: &str, rules: &str, channel: &str, fighters: Vec<Fighter>, ball_radius: f32) -> BattlePainter {
        let s = w as f32 / sim::W;
        let mut text = Text::new();
        let size = |d: f32| (d * s).round().max(2.0) as u32;
        let balls = fighters.iter().map(|f| sprite(&mut text, f, size(2.0 * ball_radius))).collect();
        let icons = fighters.iter().map(|f| sprite(&mut text, f, size(ICON))).collect();
        let big = fighters.iter().map(|f| sprite(&mut text, f, size(190.0))).collect();
        // calm picture: near-black, one soft grey ring
        let mut backdrop = Pixmap::new(w, h).unwrap();
        backdrop.fill(hex(BG));
        let ring = PathBuilder::from_circle(CX * s, CY * s, R * s).unwrap();
        stroke(&mut backdrop, &ring, with_alpha(hex(RING), 0.12), 22.0 * s);
        stroke(&mut backdrop, &ring, hex(RING), 7.0 * s);
        let colors = fighters.iter().map(|f| rgb(f.color)).collect();
        // "Flag Battle: Europe #1" → FLAG BATTLE / EUROPE #1
        let (one, two) = title.split_once(':').unwrap_or((title, "Who will win?"));
        BattlePainter {
            s,
            text,
            colors,
            balls,
            icons,
            big,
            backdrop,
            title: one.trim().to_uppercase(),
            title2: two.trim().to_uppercase(),
            rules: rules.to_string(),
            channel: channel.to_string(),
            fighters,
            last_strings: Vec::new(),
        }
    }

    pub fn colors(&self) -> Vec<[u8; 3]> {
        self.colors.clone()
    }

    #[allow(clippy::too_many_arguments)]
    fn txt(&mut self, pm: &mut Pixmap, t: &str, x: f32, y: f32, size: f32, color: Color, align: Align, max_w: f32) {
        let s = self.s;
        let w = self.text.measure(t, size * s, true);
        let size = if w > max_w * s { (size * s * max_w * s / w).floor().max(4.0) } else { size * s };
        self.text.draw(pm, t, x * s, y * s, size, true, color, align);
        self.last_strings.push(t.to_string());
    }

    fn circle(&self, pm: &mut Pixmap, x: f32, y: f32, r: f32, c: Color) {
        if let Some(p) = PathBuilder::from_circle(x * self.s, y * self.s, (r * self.s).max(0.3)) {
            fill_path(pm, &p, c);
        }
    }

    /// Paint the frame for the simulation's current state. Call once per step, in order.
    pub fn paint(&mut self, pm: &mut Pixmap, sim: &Sim) {
        self.last_strings.clear();
        pm.data_mut().copy_from_slice(self.backdrop.data());
        let s = self.s;
        let n = sim.balls.len();
        let r = sim.cfg.ball_radius;
        // a ball going out shakes the arena for a moment
        let k = (1.0 - sim.since_boom / 0.4).max(0.0);
        let (ox, oy) = (14.0 * k * (sim.t * 71.0).sin(), 14.0 * k * (sim.t * 93.0).cos());

        self.paint_header(pm, sim);

        // the wall lights up on a bounce
        let pulse = (1.0 - sim.since_bounce / 0.25).max(0.0);
        if pulse > 0.0 {
            let ring = PathBuilder::from_circle(CX * s, CY * s, R * s).unwrap();
            stroke(pm, &ring, Color::from_rgba(1.0, 1.0, 1.0, 0.35 * pulse).unwrap(), 7.0 * s);
        }

        // links: thin clean lines, one path per ball
        for i in 0..n {
            let b = &sim.balls[i];
            if !b.alive || b.links.is_empty() {
                continue;
            }
            let mut pb = PathBuilder::new();
            for &a in &b.links {
                let (ax, ay) = anchor(a);
                pb.move_to((b.x + ox) * s, (b.y + oy) * s);
                pb.line_to((ax + ox) * s, (ay + oy) * s);
            }
            if let Some(path) = pb.finish() {
                stroke(pm, &path, col(self.colors[i], 0.95), 3.0 * s);
            }
            for &a in &b.links {
                let (ax, ay) = anchor(a);
                self.circle(pm, ax + ox, ay + oy, 5.0, col(self.colors[i], 1.0));
            }
        }
        // links cut a moment ago flash white
        for f in &sim.flashes {
            let a = 1.0 - f.age / 0.25;
            let mut pb = PathBuilder::new();
            pb.move_to((f.from.0 + ox) * s, (f.from.1 + oy) * s);
            pb.line_to((f.to.0 + ox) * s, (f.to.1 + oy) * s);
            if let Some(path) = pb.finish() {
                stroke(pm, &path, Color::from_rgba(1.0, 1.0, 1.0, 0.9 * a).unwrap(), (2.0 + 6.0 * a) * s);
            }
        }
        // balls: the flag with a thin light outline; a short glow in its colour on a bounce
        for i in 0..n {
            let b = &sim.balls[i];
            if !b.alive {
                continue;
            }
            let (x, y) = (b.x + ox, b.y + oy);
            let hit = (1.0 - b.since_bounce / 0.22).max(0.0);
            if hit > 0.0 {
                self.circle(pm, x, y, r + 10.0 * hit, col(self.colors[i], 0.4 * hit));
            }
            // placed between pixels, not snapped to them: snapping makes slow motion judder
            let sp = &self.balls[i];
            let paint = PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
            let at = Transform::from_translate(x * s - sp.width() as f32 / 2.0, y * s - sp.height() as f32 / 2.0);
            pm.draw_pixmap(0, 0, sp.as_ref(), &paint, at, None);
            if let Some(ring) = PathBuilder::from_circle(x * s, y * s, r * s) {
                stroke(pm, &ring, Color::from_rgba(1.0, 1.0, 1.0, 0.9).unwrap(), 2.5 * s);
            }
        }
        for p in &sim.particles {
            let a = 1.0 - p.age / p.life;
            self.circle(pm, p.x + ox, p.y + oy, p.size * (0.4 + 0.6 * a), col(p.color, a));
        }
        // opening: 3 · 2 · 1 over the arena while the balls collect links, then GO!
        let (warm, go) = (sim.warmup(), sim.t - sim.cfg.warmup_seconds);
        if warm > 0.0 {
            let (digit, frac) = (warm.ceil() as u32, warm.fract());
            let size = 300.0 * (0.7 + 0.3 * frac);
            self.txt(pm, &digit.to_string(), CX, CY, size, Color::from_rgba(1.0, 1.0, 1.0, 0.12 + 0.3 * frac).unwrap(), Align::Center, 600.0);
        } else if sim.cfg.warmup_seconds > 0.0 && go < 0.7 {
            let a = 1.0 - go / 0.7;
            self.txt(pm, "GO!", CX, CY, 260.0 + 160.0 * (1.0 - a), Color::from_rgba(0.98, 0.8, 0.08, a).unwrap(), Align::Center, 900.0);
        }
        self.paint_board(pm, sim);
        if let Some((w, at)) = sim.winner {
            self.paint_winner(pm, w, sim.t - at);
        }
    }

    fn paint_header(&mut self, pm: &mut Pixmap, sim: &Sim) {
        // always on screen: this is a game, not news
        let s = self.s;
        let amber = hex("#fbbf24");
        if let Some(p) = rounded_rect((sim::W / 2.0 - 215.0) * s, 52.0 * s, 430.0 * s, 46.0 * s, 23.0 * s) {
            stroke(pm, &p, with_alpha(amber, 0.8), 2.0 * s);
        }
        self.txt(pm, NOT_REAL, sim::W / 2.0, 75.0, 26.0, amber, Align::Center, 400.0);
        // two big lines, the second in the channel's accent colour
        let (one, two) = (self.title.clone(), self.title2.clone());
        self.txt(pm, &one, sim::W / 2.0, 200.0, 108.0, Color::WHITE, Align::Center, 1000.0);
        self.txt(pm, &two, sim::W / 2.0, 314.0, 108.0, hex(ACCENT), Align::Center, 1000.0);
        if sim.sudden_death() {
            // red and beating: from now on nobody gets a new link
            let beat = 0.75 + 0.25 * (sim.t * 9.0).sin();
            self.txt(pm, "SUDDEN DEATH · NO NEW LINKS", sim::W / 2.0, 404.0, 42.0, Color::from_rgba(1.0, 0.25, 0.3, beat).unwrap(), Align::Center, 1000.0);
        } else if sim.winner.is_none() {
            let rules = self.rules.clone();
            self.txt(pm, &rules, sim::W / 2.0, 404.0, 38.0, Color::from_rgba(1.0, 1.0, 1.0, 0.55).unwrap(), Align::Center, 1000.0);
        }
        // the strip YouTube covers with its own title: nothing that must be read
        if !self.channel.is_empty() {
            let ch = format!("{} · a new battle every day", self.channel);
            self.txt(pm, &ch, sim::W / 2.0, 1775.0, 30.0, Color::from_rgba(1.0, 1.0, 1.0, 0.28).unwrap(), Align::Center, 800.0);
        }
    }

    /// One row under the arena: each flag with its number of links below it, or a
    /// crossed-out flag and OUT. Kept left of YouTube's buttons and above the strip
    /// it covers at the bottom.
    fn paint_board(&mut self, pm: &mut Pixmap, sim: &Sim) {
        let n = sim.balls.len();
        let (left, right) = (100.0, 900.0);
        let step = if n > 1 { (right - left) / (n - 1) as f32 } else { 0.0 };
        let s = self.s;
        for i in 0..n {
            let x = if n > 1 { left + i as f32 * step } else { sim::W / 2.0 };
            let b = &sim.balls[i];
            let icon = &self.icons[i];
            let paint = PixmapPaint { opacity: if b.alive { 1.0 } else { 0.3 }, ..Default::default() };
            pm.draw_pixmap((x * s - icon.width() as f32 / 2.0).round() as i32, (BOARD_Y * s - icon.height() as f32 / 2.0).round() as i32, icon.as_ref(), &paint, Transform::identity(), None);
            let name = self.fighters[i].name.clone();
            let room = (step - 14.0).clamp(60.0, 170.0);
            if b.alive {
                if let Some(ring) = PathBuilder::from_circle(x * s, BOARD_Y * s, ICON / 2.0 * s) {
                    stroke(pm, &ring, col(self.colors[i], 1.0), 3.0 * s);
                }
                let count = b.links.len().to_string();
                self.txt(pm, &count, x, BOARD_Y + 88.0, 56.0, Color::WHITE, Align::Center, room);
                self.txt(pm, &name, x, BOARD_Y + 140.0, 26.0, Color::from_rgba(1.0, 1.0, 1.0, 0.6).unwrap(), Align::Center, room);
            } else {
                // crossed out
                let k = ICON * 0.24;
                let mut pb = PathBuilder::new();
                pb.move_to((x - k) * s, (BOARD_Y - k) * s);
                pb.line_to((x + k) * s, (BOARD_Y + k) * s);
                pb.move_to((x + k) * s, (BOARD_Y - k) * s);
                pb.line_to((x - k) * s, (BOARD_Y + k) * s);
                if let Some(path) = pb.finish() {
                    stroke(pm, &path, hex("#ef4444"), 5.0 * s);
                }
                self.txt(pm, "OUT", x, BOARD_Y + 88.0, 42.0, Color::from_rgba(1.0, 1.0, 1.0, 0.35).unwrap(), Align::Center, room);
                self.txt(pm, &name, x, BOARD_Y + 140.0, 26.0, Color::from_rgba(1.0, 1.0, 1.0, 0.25).unwrap(), Align::Center, room);
            }
        }
    }

    fn paint_winner(&mut self, pm: &mut Pixmap, w: usize, since: f32) {
        let s = self.s;
        let pop = ease_out_back((since / 0.35).min(1.0) as f64);
        let (cx, cy) = (sim::W / 2.0, CY);
        let (bw, bh) = (940.0 * pop, 330.0 * pop);
        if let Some(p) = rounded_rect((cx - bw / 2.0) * s, (cy - bh / 2.0) * s, bw * s, bh * s, 36.0 * s) {
            fill_path(pm, &p, Color::from_rgba8(8, 10, 26, 232));
            stroke(pm, &p, col(self.colors[w], 0.25), 16.0 * s);
            stroke(pm, &p, col(self.colors[w], 1.0), 5.0 * s);
        }
        if since < 0.2 {
            return;
        }
        let big = &self.big[w];
        pm.draw_pixmap((cx * s - big.width() as f32 / 2.0).round() as i32, ((cy - 250.0) * s - big.height() as f32 / 2.0).round() as i32, big.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        if let Some(ring) = PathBuilder::from_circle(cx * s, (cy - 250.0) * s, 95.0 * s) {
            stroke(pm, &ring, Color::WHITE, 5.0 * s);
        }
        let line = format!("{} WINS!", self.fighters[w].name.to_uppercase());
        self.txt(pm, &line, cx, cy - 20.0, 120.0, Color::WHITE, Align::Center, 860.0);
        let follow = if self.channel.is_empty() { "Follow for tomorrow's battle".to_string() } else { format!("Follow {} · new battle tomorrow", self.channel) };
        self.txt(pm, &follow, cx, cy + 95.0, 38.0, with_alpha(hex("#22d3ee"), 1.0), Align::Center, 860.0);
    }
}

/// The whole fight without drawing it: every sound and the video's length in seconds.
fn dry_run(cfg: &crate::config::BattleConfig, colors: Vec<[u8; 3]>) -> (Vec<sim::Event>, f32, usize) {
    let mut sim = Sim::new(cfg, colors);
    let mut frames = 0;
    while !sim.finished() {
        sim.step(1.0 / FPS_SIM);
        frames += 1;
    }
    (std::mem::take(&mut sim.events), frames as f32 / FPS_SIM, sim.winner.map(|w| w.0).unwrap_or(0))
}

/// Name of the ball that wins this folder's fight (for titles and descriptions).
pub fn winner(dir: &Path, cfg: &crate::config::VideoConfig) -> Result<(String, f32)> {
    let (fighters, errors) = load(dir)?;
    if !errors.is_empty() {
        bail!("battle.csv has errors:\n  {}", errors.join("\n  "));
    }
    let (_, secs, w) = dry_run(&cfg.battle, fighters.iter().map(|f| rgb(f.color)).collect());
    Ok((fighters[w].name.clone(), secs))
}

pub fn render(dir: &Path, cfg: &crate::config::VideoConfig, preview: bool, audio: impl FnOnce(f64) -> Result<Option<crate::encode::AudioSpec>>) -> Result<PathBuf> {
    let (fighters, errors) = load(dir)?;
    if !errors.is_empty() {
        bail!("battle.csv has errors:\n  {}", errors.join("\n  "));
    }
    let ch = crate::config::ChannelConfig::load_or_default(Path::new("channel.toml"))?;
    let (scale, fps) = if preview { (0.5, 30u32) } else { (1.0, 60u32) };
    let (w, h) = ((1080.0 * scale) as u32, (1920.0 * scale) as u32);
    let title = if cfg.title.is_empty() { "Flag Battle" } else { cfg.title.as_str() };
    let rules = if cfg.subtitle.is_empty() { "Lose every link and you're out".to_string() } else { cfg.subtitle.clone() };
    let mut painter = BattlePainter::new(w, h, title, &rules, &ch.name, fighters, cfg.battle.ball_radius);

    // pass 1: the fight decides the sound track and the length
    let (events, secs, _) = dry_run(&cfg.battle, painter.colors());
    let out_dir = dir.join("out");
    std::fs::create_dir_all(&out_dir)?;
    let out = out_dir.join("short.mp4");
    let wav = out_dir.join("short.fx.wav");
    audio::write_wav(&wav, &audio::mix(&events, secs))?;
    let mut enc = crate::encode::Encoder::start(&out, w, h, fps, audio(secs as f64)?)?;
    enc.set_track(wav);

    // pass 2: the same fight again, drawn (the physics always runs at 60 steps a second)
    let mut sim = Sim::new(&cfg.battle, painter.colors());
    let mut pm = Pixmap::new(w, h).unwrap();
    let every = (FPS_SIM as u32 / fps).max(1) as usize;
    let total = (secs * FPS_SIM).round() as usize;
    for f in 0..total {
        sim.step(1.0 / FPS_SIM);
        if f % every != 0 {
            continue;
        }
        painter.paint(&mut pm, &sim);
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
    use crate::config::BattleConfig;
    use sim::VICTORY_S;

    fn week(rows: &str) -> PathBuf {
        let dir = crate::testutil::temp_week("x\n");
        std::fs::write(dir.join("battle.csv"), format!("name,image,color\n{rows}")).unwrap();
        dir
    }

    const SIX: &str = "Germany,,#ffce00\nFrance,,#3b82f6\nItaly,,#22c55e\nSpain,,#f97316\nUK,,#e11d48\nPoland,,#f1f5f9\n";

    #[test]
    fn loads_fighters_and_reports_problems() {
        let (f, e) = load(&week(SIX)).unwrap();
        assert_eq!((f.len(), e.len()), (6, 0));
        assert_eq!(f[1].name, "France");
        let (_, e) = load(&week("Germany,,#ffce00\nGermany,flags/zz.png,yellow\n,,#000000\n")).unwrap();
        assert!(e.iter().any(|m| m.contains("listed twice")), "{e:?}");
        assert!(e.iter().any(|m| m.contains("image not found")), "{e:?}");
        assert!(e.iter().any(|m| m.contains("color must look like")), "{e:?}");
        assert!(e.iter().any(|m| m.contains("name is empty")), "{e:?}");
        let (_, e) = load(&week("Germany,,#ffce00\n")).unwrap();
        assert!(e.iter().any(|m| m.contains("2–8 rows")), "{e:?}");
    }

    #[test]
    fn frame_shows_title_board_and_then_the_winner() {
        let (fighters, _) = load(&week(SIX)).unwrap();
        let cfg = BattleConfig::default();
        let mut p = BattlePainter::new(540, 960, "FLAG BATTLE: EUROPE #1", "Lose every link and you're out", "GlobeMetrics", fighters, cfg.ball_radius);
        let mut sim = Sim::new(&cfg, p.colors());
        let mut pm = Pixmap::new(540, 960).unwrap();
        sim.step(1.0 / 60.0);
        p.paint(&mut pm, &sim);
        for want in ["FLAG BATTLE", "EUROPE #1", "Lose every link and you're out", NOT_REAL, "Germany", "Poland", "5"] {
            assert!(p.last_strings.iter().any(|s| s == want), "{want}: {:?}", p.last_strings);
        }
        // the arena ring is light grey at its top point
        let px = p.backdrop.pixel(270, ((CY - R) * 0.5) as u32).unwrap();
        assert!(px.red() > 140 && px.green() > 140 && px.blue() > 150, "{px:?}");
        while !sim.finished() {
            sim.step(1.0 / 60.0);
            p.paint(&mut pm, &sim);
        }
        let name = p.fighters[sim.winner.unwrap().0].name.to_uppercase();
        assert!(p.last_strings.contains(&format!("{name} WINS!")), "{:?}", p.last_strings);
        assert!(p.last_strings.iter().any(|s| s == NOT_REAL), "the note stays to the last frame");
        assert!(p.last_strings.iter().any(|s| s == "OUT"));
    }

    #[test]
    fn winner_is_known_without_rendering() {
        let dir = week(SIX);
        let cfg = crate::config::VideoConfig::default();
        let (a, secs) = winner(&dir, &cfg).unwrap();
        assert_eq!(winner(&dir, &cfg).unwrap().0, a);
        assert!(secs > VICTORY_S && secs <= cfg.battle.max_seconds + VICTORY_S + 0.1, "{secs}");
    }
}
