use crate::camera::HeightFollow;
use crate::config::{ChannelConfig, Style, VideoConfig};
use crate::walk::WalkPainter;
use crate::data::Dataset;
use crate::draw::{Overlay, Painter};
use crate::encode::{AudioSpec, Encoder};
use crate::layout::Layout;
use crate::scene::{Crossfade, RankTracker};
use crate::timeline::{Format, Phase, PillarTimeline, Timeline};
use anyhow::{bail, Result};
use std::path::{Path, PathBuf};
use tiny_skia::Pixmap;

const MUSIC_EXT: [&str; 5] = ["mp3", "m4a", "wav", "ogg", "flac"];

fn tracks_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| MUSIC_EXT.contains(&e.to_ascii_lowercase().as_str()))
        })
        .collect()
}

/// Track for this video: `cfg.music` (relative to the week folder), else a stable
/// pick from `music_dir/<style>/` (race, pillars, lines, quiz: a mood per style)
/// when that folder has tracks, else from `music_dir`.
pub fn pick_music(cfg: &VideoConfig, week_dir: &Path, music_dir: &Path) -> Option<PathBuf> {
    if let Some(m) = &cfg.music {
        return Some(week_dir.join(m));
    }
    let style = format!("{:?}", cfg.style).to_lowercase();
    let mut tracks = tracks_in(&music_dir.join(style));
    if tracks.is_empty() {
        tracks = tracks_in(music_dir);
    }
    if tracks.is_empty() {
        return None;
    }
    tracks.sort();
    // FNV-1a over the title: same video always gets the same track
    let h = cfg.title.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    Some(tracks.swap_remove((h % tracks.len() as u64) as usize))
}

/// Render `out/thumb.png` (1280×720) at `year` (default: last year) with a big title overlay.
pub fn thumb(week_dir: &Path, year: Option<f64>) -> Result<PathBuf> {
    let cfg = VideoConfig::load(&week_dir.join("video.toml"))?;
    if cfg.style == Style::Pillars {
        return thumb_pillars(week_dir, &cfg);
    }
    if cfg.style == Style::Lines {
        return thumb_lines(week_dir, &cfg);
    }
    if cfg.style == Style::Quiz || cfg.style == Style::Countdown || cfg.style == Style::Battle {
        bail!("quiz, battle and countdown videos are Shorts only: YouTube picks the Short's thumbnail");
    }
    let ds = Dataset::load(week_dir)?;
    let ch = ChannelConfig::load_or_default(Path::new("channel.toml"))?;
    let layout = Layout::landscape(1.0, cfg.top_n);
    let year = year.unwrap_or(ds.last);
    let mut tracker = RankTracker::new(ds.items.len(), layout.top_n);
    let mut fs = tracker.step(&ds, year, 1.0 / 60.0);
    for _ in 0..120 {
        fs = tracker.step(&ds, year, 1.0 / 60.0);
    }
    let mut painter = Painter::new(&ds, &cfg, &ch, layout.clone())?;
    let mut pm = Pixmap::new(layout.width, layout.height).unwrap();
    painter.paint_thumb(&mut pm, &fs);
    save_thumb(&pm, week_dir)
}

/// Where the soundtrack comes from.
#[derive(Debug, Clone, Default)]
pub enum MusicChoice {
    /// video.toml `music`, else a track from ./music
    #[default]
    Auto,
    Path(PathBuf),
    Off,
}

#[derive(Debug, Clone, Default)]
pub struct RenderOpts {
    pub preview: bool,
    pub bars: Option<usize>,
    pub short_bars: Option<usize>,
    pub music: MusicChoice,
}

/// Bars shown for this format: CLI override, else video.toml.
pub fn effective_top_n(cfg: &VideoConfig, fmt: Format, opts: &RenderOpts) -> Result<usize> {
    let n = match fmt {
        Format::Main => opts.bars.unwrap_or(cfg.top_n),
        Format::Short => opts.short_bars.unwrap_or(cfg.top_n_short),
    };
    if !(1..=20).contains(&n) {
        bail!("--bars/--short-bars must be 1–20 (got {n})");
    }
    Ok(n)
}

fn resolve_audio(cfg: &VideoConfig, week_dir: &Path, opts: &RenderOpts, duration: f64) -> Result<Option<AudioSpec>> {
    let track = match &opts.music {
        MusicChoice::Off => None,
        MusicChoice::Path(p) => Some(p.clone()),
        MusicChoice::Auto => pick_music(cfg, week_dir, Path::new("music")),
    };
    Ok(match track {
        Some(path) if path.exists() => Some(AudioSpec { path, duration }),
        Some(path) => bail!("music file not found: {}", path.display()),
        None => {
            eprintln!("warning: no music (set music in video.toml or add tracks to ./music); rendering with sound effects only");
            None
        }
    })
}

/// Sound cues for a phase change shared by every chart style: a hit on the intro, a
/// whoosh when the data starts moving, a riser into the final result, a hit when it
/// lands and a pop when the end card's buttons appear.
fn phase_cues(enc: &mut Encoder, prev: Option<&Phase>, phase: &Phase, hold_at: f64) {
    use crate::sound::Sfx;
    let kind = |p: &Phase| std::mem::discriminant(p);
    if prev.is_some_and(|p| kind(p) == kind(phase)) {
        return;
    }
    if prev.is_none() && !matches!(phase, Phase::Intro { .. }) {
        enc.cue(Sfx::Boom); // Shorts have no intro card: the hit lands on frame 1
    }
    match phase {
        Phase::Intro { .. } => enc.cue(Sfx::Boom),
        Phase::Race { .. } => enc.cue(Sfx::Whoosh),
        Phase::Hold => {
            enc.cue_at(hold_at - 2.1, Sfx::Riser);
            enc.cue(Sfx::Boom);
        }
        Phase::End { .. } => enc.cue(Sfx::Pop),
    }
}

/// The Short's opening question: video.toml `hook`, else a generic one for the style.
fn hook_text(cfg: &VideoConfig, fmt: Format, end: Option<String>) -> String {
    if fmt != Format::Short {
        return String::new();
    }
    if !cfg.hook.trim().is_empty() {
        return cfg.hook.trim().to_string();
    }
    match (cfg.style, end) {
        (Style::Pillars, _) => "Can you guess #1?".into(),
        (Style::Lines, Some(e)) => format!("Who wins by {e}?"),
        (_, Some(e)) => format!("Who is #1 in {e}?"),
        _ => String::new(),
    }
}

/// Seconds at which `tl` reaches its Hold phase.
fn hold_seconds(total: u64, fps: u32, phase_at: impl Fn(u64) -> Phase) -> f64 {
    (0..total).find(|&f| matches!(phase_at(f), Phase::Hold)).unwrap_or(total) as f64 / fps as f64
}

/// Downscale a 1920×1080 frame to out/thumb.png (1280×720).
fn save_thumb(pm: &Pixmap, week_dir: &Path) -> Result<PathBuf> {
    // background is opaque, so premultiplied RGBA == straight RGBA
    let img = image::RgbaImage::from_raw(pm.width(), pm.height(), pm.data().to_vec()).unwrap();
    let small = image::imageops::resize(&img, 1280, 720, image::imageops::FilterType::Lanczos3);
    let out_dir = week_dir.join("out");
    std::fs::create_dir_all(&out_dir)?;
    let out = out_dir.join("thumb.png");
    small.save(&out)?;
    eprintln!("wrote {}", out.display());
    Ok(out)
}

fn render_pillars(week_dir: &Path, cfg: &VideoConfig, fmt: Format, opts: &RenderOpts) -> Result<PathBuf> {
    let rows = crate::pillars::load(week_dir)?;
    let ch = ChannelConfig::load_or_default(Path::new("channel.toml"))?;
    let (scale, fps) = if opts.preview { (0.5, 30) } else { (1.0, 60) };
    let (layout, name, portrait) = match fmt {
        Format::Main => (Layout::landscape(scale, 10), "main.mp4", false),
        Format::Short => (Layout::portrait(scale, 10), "short.mp4", true),
    };
    let tl = PillarTimeline::new(fmt, cfg, rows.len(), fps);
    let out_dir = week_dir.join("out");
    std::fs::create_dir_all(&out_dir)?;
    let out = out_dir.join(name);
    let mut walk = WalkPainter::new(&rows, cfg, layout.width, layout.height, portrait)?;
    let mut cards = Painter::new(&crate::pillars::to_dataset(&rows), cfg, &ch, layout.clone())?;
    let values: Vec<f64> = rows.iter().map(|r| r.value).collect();
    let (behind, ahead) = crate::camera::visible_window(layout.width, layout.height, portrait);
    let mut follow = HeightFollow::with_window(behind, ahead);
    let mut pm = Pixmap::new(layout.width, layout.height).unwrap();
    let audio = resolve_audio(cfg, week_dir, opts, tl.total_seconds())?;
    let mut enc = Encoder::start(&out, layout.width, layout.height, fps, audio)?;
    let (first, last) = (tl.first as f64, (tl.first + tl.n - 1) as f64);
    let hook = hook_text(cfg, fmt, None);
    let total = tl.frame_count();
    let dt = 1.0 / fps as f64;
    let hold_at = hold_seconds(total, fps, |f| tl.phase_at(f));
    let mut prev: Option<Phase> = None;
    let mut reached = first.floor();
    for f in 0..total {
        let phase = tl.phase_at(f);
        phase_cues(&mut enc, prev.as_ref(), &phase, hold_at);
        prev = Some(phase);
        let p = match phase {
            Phase::Intro { .. } => first,
            Phase::Race { t } => t,
            Phase::Hold | Phase::End { .. } => last,
        };
        if p.floor() > reached {
            reached = p.floor();
            // each new pillar swooshes in; the last (the record) also chimes
            enc.cue(crate::sound::Sfx::Whoosh);
            if reached >= last {
                enc.cue(crate::sound::Sfx::Ding);
            }
        }
        let s = follow.step(&values, p, dt);
        walk.paint(&mut pm, p, s);
        cards.paint_card(&mut pm, &phase);
        cards.paint_hook(&mut pm, &hook, f as f32 / fps as f32);
        enc.write_frame(pm.data())?;
        if total >= 10 && f % (total / 10) == 0 {
            eprintln!("{name}: {}%", f * 100 / total);
        }
    }
    enc.finish()?;
    eprintln!("wrote {}", out.display());
    Ok(out)
}

/// Height scale for the pillar thumbnail: the last pillar settled, then shrunk so its
/// photo stays below the big title.
fn thumb_scale(rows: &[crate::pillars::Pillar]) -> f32 {
    let values: Vec<f64> = rows.iter().map(|r| r.value).collect();
    let p = (rows.len() - 1) as f64;
    let mut follow = HeightFollow::new();
    let mut s = 1.0;
    for _ in 0..120 {
        s = follow.step(&values, p, 1.0 / 60.0);
    }
    s * 0.7
}

fn thumb_pillars(week_dir: &Path, cfg: &VideoConfig) -> Result<PathBuf> {
    let rows = crate::pillars::load(week_dir)?;
    let ch = ChannelConfig::load_or_default(Path::new("channel.toml"))?;
    let layout = Layout::landscape(1.0, 10);
    let p = (rows.len() - 1) as f64;
    let s = thumb_scale(&rows);
    let mut pm = Pixmap::new(layout.width, layout.height).unwrap();
    // the big title replaces the small walk title
    let no_title = VideoConfig { title: String::new(), ..cfg.clone() };
    WalkPainter::new(&rows, &no_title, layout.width, layout.height, false)?.paint(&mut pm, p, s);
    let mut cards = Painter::new(&crate::pillars::to_dataset(&rows), cfg, &ch, layout)?;
    cards.paint_title_overlay(&mut pm, tiny_skia::Color::WHITE);
    save_thumb(&pm, week_dir)
}

fn render_lines(week_dir: &Path, cfg: &VideoConfig, fmt: Format, opts: &RenderOpts) -> Result<PathBuf> {
    use crate::lines::{LinePainter, LineTracker};
    let ds = Dataset::load(week_dir)?;
    let ch = ChannelConfig::load_or_default(Path::new("channel.toml"))?;
    let (scale, fps) = if opts.preview { (0.5, 30) } else { (1.0, 60) };
    let (layout, name) = match fmt {
        Format::Main => (crate::lines::layout(scale, false), "main.mp4"),
        Format::Short => (crate::lines::layout(scale, true), "short.mp4"),
    };
    let tl = Timeline::new(fmt, cfg, &ds, fps);
    let cfg = &crate::lines::fill_start(cfg, tl.start, ds.granularity);
    let ch = crate::lines::channel_for(cfg, &ch);
    let (events, ev_errors) = crate::events::parse(week_dir)?;
    if !ev_errors.is_empty() {
        bail!("events.csv has errors:\n  {}", ev_errors.join("\n  "));
    }
    // the Short may start later than the data: lines rebase at the first shown time
    let mut tracker = LineTracker::new(&ds, tl.start, tl.end, cfg.rebase);
    let mut lines = LinePainter::new(&ds, cfg, &ch, layout.clone(), tracker.scales().to_vec())?;
    let mut cards = Painter::new(&ds, cfg, &ch, layout.clone())?;
    cards.set_events(events.clone());
    let mut caption_fade = Crossfade::new(0.3);
    let out_dir = week_dir.join("out");
    std::fs::create_dir_all(&out_dir)?;
    let out = out_dir.join(name);
    let mut pm = Pixmap::new(layout.width, layout.height).unwrap();
    let audio = resolve_audio(cfg, week_dir, opts, tl.total_seconds())?;
    let mut enc = Encoder::start(&out, layout.width, layout.height, fps, audio)?;
    let total = tl.frame_count();
    let dt = 1.0 / fps as f64;
    let hold_at = hold_seconds(total, fps, |f| tl.phase_at(f));
    let mut prev: Option<Phase> = None;
    let mut last_caption = None;
    let hook = hook_text(cfg, fmt, Some(format!("{:.0}", tl.end.floor())));
    for f in 0..total {
        let phase = tl.phase_at(f);
        phase_cues(&mut enc, prev.as_ref(), &phase, hold_at);
        prev = Some(phase);
        let t = match phase {
            Phase::Intro { .. } => tl.start,
            Phase::Race { t } => t,
            Phase::Hold | Phase::End { .. } => tl.end,
        };
        let frame = tracker.step(&ds, t, dt);
        lines.paint(&mut pm, &frame, true);
        let ev = crate::events::active(&events, t);
        if ev.is_some() && ev != last_caption {
            enc.cue(crate::sound::Sfx::Pop);
        }
        last_caption = ev;
        if let Some((i, a)) = caption_fade.step(ev, dt) {
            cards.paint_caption(&mut pm, i, a);
        }
        cards.paint_card(&mut pm, &phase);
        cards.paint_hook(&mut pm, &hook, f as f32 / fps as f32);
        enc.write_frame(pm.data())?;
        if total >= 10 && f % (total / 10) == 0 {
            eprintln!("{name}: {}%", f * 100 / total);
        }
    }
    enc.finish()?;
    eprintln!("wrote {}", out.display());
    Ok(out)
}

/// Line-chart thumbnail: the finished chart (axis settled) under the big title.
fn thumb_lines(week_dir: &Path, cfg: &VideoConfig) -> Result<PathBuf> {
    use crate::lines::{LinePainter, LineTracker};
    let ds = Dataset::load(week_dir)?;
    let ch = ChannelConfig::load_or_default(Path::new("channel.toml"))?;
    let layout = crate::lines::layout(1.0, false);
    let cfg = &crate::lines::fill_start(cfg, ds.first, ds.granularity);
    let ch = crate::lines::channel_for(cfg, &ch);
    let mut tracker = LineTracker::new(&ds, ds.first, ds.last, cfg.rebase);
    let frame = tracker.step(&ds, ds.last, 1.0);
    let mut pm = Pixmap::new(layout.width, layout.height).unwrap();
    LinePainter::new(&ds, cfg, &ch, layout.clone(), tracker.scales().to_vec())?.paint(&mut pm, &frame, false);
    let fg = crate::draw::hex(&ch.colors().1);
    Painter::new(&ds, cfg, &ch, layout)?.paint_title_overlay(&mut pm, fg);
    save_thumb(&pm, week_dir)
}

pub fn render(week_dir: &Path, fmt: Format, opts: &RenderOpts) -> Result<PathBuf> {
    let preview = opts.preview;
    let cfg = VideoConfig::load(&week_dir.join("video.toml"))?;
    if !cfg.reviewed {
        bail!("video.toml has reviewed = false: check the data, then set reviewed = true");
    }
    if cfg.style == Style::Pillars {
        return render_pillars(week_dir, &cfg, fmt, opts);
    }
    if cfg.style == Style::Lines {
        return render_lines(week_dir, &cfg, fmt, opts);
    }
    if cfg.style == Style::Countdown {
        if fmt == Format::Main {
            bail!("countdown videos are Shorts only: render with --format short");
        }
        return crate::countdown::render(week_dir, &cfg, preview, |secs| resolve_audio(&cfg, week_dir, opts, secs));
    }
    if cfg.style == Style::Battle {
        if fmt == Format::Main {
            bail!("battle videos are Shorts only: render with --format short");
        }
        return crate::battle::render(week_dir, &cfg, preview, |secs| resolve_audio(&cfg, week_dir, opts, secs));
    }
    if cfg.style == Style::Quiz {
        if fmt == Format::Main {
            bail!("quiz videos are Shorts only: render with --format short");
        }
        return crate::quiz::render(week_dir, &cfg, preview, |secs| resolve_audio(&cfg, week_dir, opts, secs));
    }
    let ds = Dataset::load(week_dir)?;
    let ch = ChannelConfig::load_or_default(Path::new("channel.toml"))?;
    let (scale, fps) = if preview { (0.5, 30) } else { (1.0, 60) };
    let (layout, name) = match fmt {
        Format::Main => (Layout::landscape(scale, effective_top_n(&cfg, fmt, opts)?), "main.mp4"),
        Format::Short => (Layout::portrait(scale, effective_top_n(&cfg, fmt, opts)?), "short.mp4"),
    };
    let tl = Timeline::new(fmt, &cfg, &ds, fps);
    let out_dir = week_dir.join("out");
    std::fs::create_dir_all(&out_dir)?;
    let out = out_dir.join(name);
    let (events, ev_errors) = crate::events::parse(week_dir)?;
    if !ev_errors.is_empty() {
        bail!("events.csv has errors:\n  {}", ev_errors.join("\n  "));
    }
    let mut painter = Painter::new(&ds, &cfg, &ch, layout.clone())?;
    painter.set_events(events.clone());
    let mut caption_fade = Crossfade::new(0.3);
    let mut leader_fade = Crossfade::new(0.4);
    let mut tracker = RankTracker::new(ds.items.len(), layout.top_n);
    let mut pm = Pixmap::new(layout.width, layout.height).unwrap();
    let audio = resolve_audio(&cfg, week_dir, opts, tl.total_seconds())?;
    let mut enc = Encoder::start(&out, layout.width, layout.height, fps, audio)?;
    let total = tl.frame_count();
    let dt = 1.0 / fps as f64;
    let hold_at = hold_seconds(total, fps, |f| tl.phase_at(f));
    let mut prev: Option<Phase> = None;
    let (mut last_caption, mut last_leader) = (None, None);
    let mut leader_since: Option<f64> = None;
    let hook = hook_text(&cfg, fmt, Some(format!("{:.0}", tl.end.floor())));
    for f in 0..total {
        let phase = tl.phase_at(f);
        phase_cues(&mut enc, prev.as_ref(), &phase, hold_at);
        prev = Some(phase);
        let year = match phase {
            Phase::Intro { .. } => tl.start,
            Phase::Race { t } => t,
            Phase::Hold | Phase::End { .. } => tl.end,
        };
        let fs = tracker.step(&ds, year, dt);
        let secs = f as f64 / fps as f64;
        if matches!(phase, Phase::Race { .. }) && last_leader.is_some() && fs.leader != last_leader && secs > 1.0 {
            // a new #1: chime + swoosh + flash on the bar
            enc.cue(crate::sound::Sfx::Ding);
            enc.cue(crate::sound::Sfx::Whoosh);
            leader_since = Some(secs);
        }
        last_leader = fs.leader;
        let ev = crate::events::active(&events, year);
        if ev.is_some() && ev != last_caption {
            enc.cue(crate::sound::Sfx::Pop);
        }
        last_caption = ev;
        let ov = Overlay {
            caption: caption_fade.step(ev, dt),
            leader: leader_fade.step(fs.leader, dt),
            new_leader: leader_since.map(|t0| (secs - t0) as f32),
        };
        painter.paint_with(&mut pm, &phase, &fs, &ov);
        painter.paint_hook(&mut pm, &hook, secs as f32);
        enc.write_frame(pm.data())?;
        if total >= 10 && f % (total / 10) == 0 {
            eprintln!("{name}: {}%", f * 100 / total);
        }
    }
    enc.finish()?;
    eprintln!("wrote {}", out.display());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_is_deterministic() {
        let dir = crate::testutil::temp_week("x\n");
        let music = dir.join("music");
        std::fs::create_dir_all(&music).unwrap();
        for f in ["a.mp3", "b.ogg", "c.wav", "notes.txt"] {
            std::fs::write(music.join(f), "").unwrap();
        }
        let cfg = VideoConfig { title: "Largest Economies".into(), ..Default::default() };
        let a = pick_music(&cfg, &dir, &music).unwrap();
        assert_eq!(Some(a.clone()), pick_music(&cfg, &dir, &music));
        assert_ne!(a.extension().unwrap(), "txt");
    }

    #[test]
    fn style_folder_wins_over_shared_tracks() {
        let dir = crate::testutil::temp_week("x\n");
        let music = dir.join("music");
        std::fs::create_dir_all(music.join("quiz")).unwrap();
        std::fs::write(music.join("shared.mp3"), "").unwrap();
        std::fs::write(music.join("quiz/upbeat.mp3"), "").unwrap();
        let quiz = VideoConfig { style: Style::Quiz, ..Default::default() };
        assert_eq!(pick_music(&quiz, &dir, &music), Some(music.join("quiz/upbeat.mp3")));
        let race = VideoConfig { title: "x".into(), ..Default::default() };
        assert_eq!(pick_music(&race, &dir, &music), Some(music.join("shared.mp3")));
    }

    #[test]
    fn explicit_music_resolves_against_week() {
        let dir = crate::testutil::temp_week("x\n");
        let cfg = VideoConfig { music: Some("song.mp3".into()), ..Default::default() };
        assert_eq!(pick_music(&cfg, &dir, Path::new("nowhere")), Some(dir.join("song.mp3")));
    }

    #[test]
    fn empty_music_dir_gives_none() {
        let dir = crate::testutil::temp_week("x\n");
        assert_eq!(pick_music(&VideoConfig::default(), &dir, &dir.join("missing")), None);
    }

    #[test]
    fn effective_top_n_defaults_and_overrides() {
        let cfg = VideoConfig::default();
        let opts = RenderOpts::default();
        assert_eq!(effective_top_n(&cfg, Format::Short, &opts).unwrap(), 8);
        assert_eq!(effective_top_n(&cfg, Format::Main, &opts).unwrap(), 10);
        let opts = RenderOpts { bars: Some(15), short_bars: Some(9), ..Default::default() };
        assert_eq!(effective_top_n(&cfg, Format::Short, &opts).unwrap(), 9);
        assert_eq!(effective_top_n(&cfg, Format::Main, &opts).unwrap(), 15);
        let bad = RenderOpts { bars: Some(21), ..Default::default() };
        assert!(effective_top_n(&cfg, Format::Main, &bad).is_err());
    }

    #[test]
    fn pillar_thumb_photo_clears_title() {
        let rows = crate::walk::tests_support::rows(&[100.0, 200.0, 300.0, 800.0]);
        let s = thumb_scale(&rows);
        let wp = WalkPainter::new(&rows, &VideoConfig::default(), 1920, 1080, false).unwrap();
        let (_, y, fw, _) = wp.pillar_rect(3, 3.0, s).unwrap();
        let photo_top = y - fw * crate::camera::PHOTO_H / crate::camera::PILLAR_W;
        assert!(photo_top >= 0.2 * 1080.0, "photo top {photo_top} under the title band");
    }
}
