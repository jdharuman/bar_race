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
const TRAIL: usize = 9;
/// Shown on every frame of every battle.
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
/// d×d ball: filled edge to edge, cut to a circle, lit from the upper left.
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
    // shading: darker towards the lower right rim, a soft highlight upper left
    for y in 0..d {
        for x in 0..d {
            let (dx, dy) = ((x as f32 - r) / r, (y as f32 - r) / r);
            let rim = (dx * dx + dy * dy).min(1.0);
            let shade = 1.0 - 0.38 * rim * (0.5 + 0.5 * ((dx + dy) * 0.7).clamp(-1.0, 1.0));
            let (hx, hy) = (dx + 0.38, dy + 0.42);
            let light = (1.0 - (hx * hx + hy * hy) / 0.2).max(0.0) * 0.28;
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
    rules: String,
    channel: String,
    /// Last positions of each ball, newest last.
    trails: Vec<Vec<(f32, f32)>>,
    /// Strings drawn by the last `paint` call (tests).
    pub last_strings: Vec<String>,
}

impl BattlePainter {
    pub fn new(w: u32, h: u32, title: &str, rules: &str, channel: &str, fighters: Vec<Fighter>, ball_radius: f32) -> BattlePainter {
        let s = w as f32 / sim::W;
        let mut text = Text::new();
        let size = |d: f32| (d * s).round().max(2.0) as u32;
        let balls = fighters.iter().map(|f| sprite(&mut text, f, size(2.0 * ball_radius))).collect();
        let icons = fighters.iter().map(|f| sprite(&mut text, f, size(58.0))).collect();
        let big = fighters.iter().map(|f| sprite(&mut text, f, size(190.0))).collect();
        let mut backdrop = crate::quiz::background(w, h);
        // arena: a dark floor and a neon border with a soft glow
        let ring = PathBuilder::from_circle(CX * s, CY * s, R * s).unwrap();
        fill_path(&mut backdrop, &ring, Color::from_rgba8(4, 6, 18, 150));
        for (width, a) in [(46.0, 0.05), (30.0, 0.08), (18.0, 0.14), (10.0, 0.3)] {
            stroke(&mut backdrop, &ring, Color::from_rgba(0.35, 0.85, 1.0, a).unwrap(), width * s);
        }
        stroke(&mut backdrop, &ring, Color::WHITE, 5.0 * s);
        let colors = fighters.iter().map(|f| rgb(f.color)).collect();
        let n = fighters.len();
        BattlePainter {
            s,
            text,
            colors,
            balls,
            icons,
            big,
            backdrop,
            title: title.to_string(),
            rules: rules.to_string(),
            channel: channel.to_string(),
            trails: vec![Vec::new(); n],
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
            stroke(pm, &ring, Color::from_rgba(0.5, 0.9, 1.0, 0.35 * pulse).unwrap(), 22.0 * s);
        }

        // links: a soft glow under a bright core, one path per ball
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
                stroke(pm, &path, col(self.colors[i], 0.16), 9.0 * s);
                stroke(pm, &path, col(self.colors[i], 0.9), 2.6 * s);
            }
            for &a in &b.links {
                let (ax, ay) = anchor(a);
                self.circle(pm, ax + ox, ay + oy, 6.0, col(self.colors[i], 1.0));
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
        // balls: trail, shadow, flag, outline
        for i in 0..n {
            let b = &sim.balls[i];
            if !b.alive {
                self.trails[i].clear();
                continue;
            }
            self.trails[i].push((b.x, b.y));
            if self.trails[i].len() > TRAIL {
                self.trails[i].remove(0);
            }
            let len = self.trails[i].len();
            for (j, &(tx, ty)) in self.trails[i].iter().enumerate().take(len.saturating_sub(1)) {
                let f = (j + 1) as f32 / len as f32;
                self.circle(pm, tx + ox, ty + oy, r * (0.45 + 0.5 * f), col(self.colors[i], 0.10 * f));
            }
            let (x, y) = (b.x + ox, b.y + oy);
            self.circle(pm, x + 5.0, y + 9.0, r, Color::from_rgba8(0, 0, 0, 90));
            let hit = (1.0 - b.since_bounce / 0.22).max(0.0);
            if hit > 0.0 {
                self.circle(pm, x, y, r + 16.0 * hit, col(self.colors[i], 0.35 * hit));
            }
            let sp = &self.balls[i];
            let (px, py) = ((x * s - sp.width() as f32 / 2.0).round() as i32, (y * s - sp.height() as f32 / 2.0).round() as i32);
            pm.draw_pixmap(px, py, sp.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
            if let Some(ring) = PathBuilder::from_circle(x * s, y * s, r * s) {
                stroke(pm, &ring, Color::from_rgba(1.0, 1.0, 1.0, 0.85).unwrap(), 3.0 * s);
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
            self.txt(pm, &digit.to_string(), CX, CY, size, Color::from_rgba(1.0, 1.0, 1.0, 0.25 + 0.6 * frac).unwrap(), Align::Center, 600.0);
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
        if let Some(p) = rounded_rect((sim::W / 2.0 - 250.0) * s, 34.0 * s, 500.0 * s, 54.0 * s, 27.0 * s) {
            fill_path(pm, &p, with_alpha(amber, 0.14));
            stroke(pm, &p, with_alpha(amber, 0.9), 2.5 * s);
        }
        self.txt(pm, NOT_REAL, sim::W / 2.0, 61.0, 30.0, amber, Align::Center, 460.0);
        let title = self.title.clone();
        self.txt(pm, &title, sim::W / 2.0, 158.0, 92.0, Color::WHITE, Align::Center, 1000.0);
        if sim.sudden_death() {
            // red and beating: from now on nobody gets a new link
            let beat = 0.75 + 0.25 * (sim.t * 9.0).sin();
            self.txt(pm, "SUDDEN DEATH · NO NEW LINKS", sim::W / 2.0, 258.0, 48.0, Color::from_rgba(1.0, 0.25, 0.3, beat).unwrap(), Align::Center, 1000.0);
        } else if sim.winner.is_none() {
            let rules = self.rules.clone();
            self.txt(pm, &rules, sim::W / 2.0, 258.0, 44.0, Color::from_rgba(0.6, 0.9, 1.0, 0.95).unwrap(), Align::Center, 1000.0);
        }
        // the strip YouTube covers with its own title: nothing that must be read
        self.txt(pm, "LAST FLAG STANDING WINS", sim::W / 2.0, 1712.0, 40.0, Color::from_rgba(1.0, 1.0, 1.0, 0.3).unwrap(), Align::Center, 800.0);
        if !self.channel.is_empty() {
            let ch = format!("{} · a new battle every day", self.channel);
            self.txt(pm, &ch, sim::W / 2.0, 1772.0, 30.0, Color::from_rgba(1.0, 1.0, 1.0, 0.3).unwrap(), Align::Center, 800.0);
        }
    }

    /// Who is still in and with how many links: two columns under the arena, clear of
    /// YouTube's buttons on the right and of the strip at the bottom it covers.
    fn paint_board(&mut self, pm: &mut Pixmap, sim: &Sim) {
        let n = sim.balls.len();
        let per_col = n.div_ceil(2);
        let (top, step) = (1420.0, (258.0 / per_col as f32).min(86.0));
        let (left, width, gap) = (40.0, 425.0, 20.0);
        // every ball keeps its row for the whole fight: rows that swap places all the
        // time are unreadable
        let slot = |i: usize| ((i / per_col) as f32, top + (i % per_col) as f32 * step);
        let most = sim.balls.iter().map(|b| b.links.len()).max().unwrap_or(1).max(10) as f32;
        let s = self.s;
        let big = step >= 80.0;
        for i in 0..n {
            let (column, y) = slot(i);
            let x0 = left + column * (width + gap);
            let b = &sim.balls[i];
            let a = if b.alive { 1.0 } else { 0.38 };
            if let Some(p) = rounded_rect(x0 * s, (y - step * 0.45) * s, width * s, step * 0.9 * s, 16.0 * s) {
                fill_path(pm, &p, Color::from_rgba(1.0, 1.0, 1.0, 0.08 * a).unwrap());
                if b.alive {
                    stroke(pm, &p, col(self.colors[i], 0.55), 2.0 * s);
                }
            }
            let icon = &self.icons[i];
            let paint = PixmapPaint { opacity: a, ..Default::default() };
            pm.draw_pixmap(((x0 + 12.0) * s).round() as i32, (y * s - icon.height() as f32 / 2.0).round() as i32, icon.as_ref(), &paint, Transform::identity(), None);
            let name = self.fighters[i].name.clone();
            self.txt(pm, &name, x0 + 82.0, y, if big { 38.0 } else { 32.0 }, Color::from_rgba(1.0, 1.0, 1.0, a).unwrap(), Align::Left, 170.0);
            if b.alive {
                // bar of links, the count at its right end
                let bw = 82.0 * (b.links.len() as f32 / most).min(1.0);
                if let Some(p) = rounded_rect((x0 + 262.0) * s, (y - 8.0) * s, bw.max(4.0) * s, 16.0 * s, 8.0 * s) {
                    fill_path(pm, &p, col(self.colors[i], 0.95));
                }
                let count = b.links.len().to_string();
                self.txt(pm, &count, x0 + width - 14.0, y, if big { 42.0 } else { 34.0 }, col(self.colors[i], 1.0), Align::Right, 64.0);
            } else {
                self.txt(pm, "OUT", x0 + width - 14.0, y, if big { 34.0 } else { 28.0 }, Color::from_rgba(1.0, 0.3, 0.35, 0.9).unwrap(), Align::Right, 90.0);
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
    // clear title: what this is ("FLAG BATTLE: EUROPE #1"), then the question and the rule
    let title = if cfg.title.is_empty() { "FLAG BATTLE".to_string() } else { cfg.title.to_uppercase() };
    let hook = if cfg.hook.is_empty() { "Who will win?" } else { cfg.hook.as_str() };
    let rule = if cfg.subtitle.is_empty() { "Lose every link and you're out" } else { cfg.subtitle.as_str() };
    let rules = format!("{hook} {rule}");
    let mut painter = BattlePainter::new(w, h, &title, &rules, &ch.name, fighters, cfg.battle.ball_radius);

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
        let mut p = BattlePainter::new(540, 960, "FLAG BATTLE: EUROPE #1", "Who will win? Lose every link and you're out", "GlobeMetrics", fighters, cfg.ball_radius);
        let mut sim = Sim::new(&cfg, p.colors());
        let mut pm = Pixmap::new(540, 960).unwrap();
        sim.step(1.0 / 60.0);
        p.paint(&mut pm, &sim);
        for want in ["FLAG BATTLE: EUROPE #1", "Who will win? Lose every link and you're out", NOT_REAL, "Germany", "Poland"] {
            assert!(p.last_strings.iter().any(|s| s == want), "{want}: {:?}", p.last_strings);
        }
        // the arena border is white at its top point
        let px = p.backdrop.pixel(270, ((CY - R) * 0.5) as u32).unwrap();
        assert!(px.red() > 200 && px.green() > 200 && px.blue() > 200, "{px:?}");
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
