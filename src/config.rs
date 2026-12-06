use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A stretch of data time played at its own pace.
#[derive(Debug, Clone, Deserialize)]
pub struct PaceSection {
    pub from: f64,
    pub to: f64,
    pub seconds_per_year: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct VideoConfig {
    pub title: String,
    pub subtitle: String,
    pub unit_prefix: String,
    pub unit_suffix: String,
    pub top_n: usize,
    pub top_n_short: usize,
    /// Seconds per calendar year; None = default for the data's granularity.
    pub seconds_per_year: Option<f64>,
    pub pace: Vec<PaceSection>,
    pub short_seconds: f64,
    pub music: Option<PathBuf>,
    pub number_style: crate::fmt::NumberStyle,
    pub style: Style,
    pub seconds_per_pillar: f64,
    pub pillar_color: String,
    pub pillar_colors: PillarColors,
    pub bar_colors: BarColors,
    pub reviewed: bool,
    pub colors: BTreeMap<String, String>,
    /// Line chart: draw each line as `rebase × value / value at the first shown time`
    /// (e.g. 1000 = "value of $1,000 invested"). None = raw values.
    pub rebase: Option<f64>,
    /// Line chart look: `default` follows channel.toml; `neon` = black background,
    /// vivid glowing lines.
    pub look: Look,
    /// Short question shown over the first seconds of the Short ("Who overtakes
    /// Germany?"). Empty = a generic one for the style.
    pub hook: String,
    /// Tether battle settings (style = "battle").
    pub battle: BattleConfig,
}

/// Tether battle: balls bounce in a round arena, each tied to the wall by links;
/// a ball's body cuts the others' links and a ball with no link left is out.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BattleConfig {
    /// Same seed, same fight.
    pub seed: u64,
    /// Ball speed in pixels per second on the 1080x1920 frame.
    pub speed: f32,
    pub ball_radius: f32,
    pub starting_links: usize,
    /// Links a wall bounce adds, whatever the number of balls left.
    pub links_per_bounce: usize,
    /// Extra links a wall bounce adds for every other ball still in. With many balls
    /// a link is cut within a second, so a fixed number per bounce ends the fight at
    /// once; this keeps every stage of it about equally hard.
    pub links_per_opponent: usize,
    /// Angle (radians) of arena wall over which one bounce's new links are spread
    /// around the bounce point. Narrow = a bundle that one crossing ball cuts whole.
    pub link_spread: f32,
    /// Opening in which balls bounce and collect links but nothing is cut yet
    /// (3 · 2 · 1 · GO). Without it most balls are out before their first bounce.
    pub warmup_seconds: f32,
    /// After losing a link a ball's other links are safe for this long. Without it
    /// six balls cut each other's links faster than any bounce can replace them.
    pub cut_shield_seconds: f32,
    /// From this second on wall bounces add no links, so the fight ends. 0 = never.
    pub sudden_death_seconds: f32,
    /// At this second the ball with the most links wins. 0 = no limit.
    pub max_seconds: f32,
}

impl Default for BattleConfig {
    fn default() -> Self {
        Self { seed: 1, speed: 520.0, ball_radius: 34.0, starting_links: 5, links_per_bounce: 3, links_per_opponent: 0, link_spread: 0.1, warmup_seconds: 3.0, cut_shield_seconds: 0.3, sudden_death_seconds: 30.0, max_seconds: 52.0 }
    }
}

impl Default for VideoConfig {
    fn default() -> Self {
        Self {
            title: String::new(),
            subtitle: String::new(),
            unit_prefix: String::new(),
            unit_suffix: String::new(),
            top_n: 10,
            top_n_short: 8,
            seconds_per_year: None,
            pace: Vec::new(),
            short_seconds: 38.0,
            music: None,
            number_style: Default::default(),
            style: Style::Race,
            seconds_per_pillar: 2.5,
            pillar_color: "#d9822b".into(),
            pillar_colors: PillarColors::Single,
            bar_colors: Default::default(),
            reviewed: false,
            colors: BTreeMap::new(),
            rebase: None,
            look: Look::Default,
            hook: String::new(),
            battle: BattleConfig::default(),
        }
    }
}

impl VideoConfig {
    /// Out-of-range settings, as human-readable messages (empty = OK).
    pub fn problems(&self) -> Vec<String> {
        let mut p = Vec::new();
        if !(1..=20).contains(&self.top_n) {
            p.push(format!("top_n must be 1–20 (got {})", self.top_n));
        }
        if !(1..=20).contains(&self.top_n_short) {
            p.push(format!("top_n_short must be 1–20 (got {})", self.top_n_short));
        }
        let pace_ok = |s: f64| s > 0.0 && s <= 60.0;
        if let Some(s) = self.seconds_per_year.filter(|s| !pace_ok(*s)) {
            p.push(format!("seconds_per_year must be > 0 and ≤ 60 (got {s})"));
        }
        if self.hook.chars().count() > 40 {
            p.push(format!("hook must be at most 40 characters (got {})", self.hook.chars().count()));
        }
        let b = &self.battle;
        if !(20.0..=110.0).contains(&b.ball_radius) || !(100.0..=2000.0).contains(&b.speed) {
            p.push("[battle] ball_radius must be 20–110 and speed 100–2000".to_string());
        }
        if !(1..=50).contains(&b.starting_links) || b.links_per_bounce > 10 || b.links_per_opponent > 5 {
            p.push("[battle] starting_links must be 1–50 and links_per_bounce 0–10".to_string());
        }
        if !(0.0..=10.0).contains(&b.warmup_seconds) || !(0.0..=2.0).contains(&b.cut_shield_seconds) || !(0.0..=6.3).contains(&b.link_spread) {
            p.push("[battle] warmup_seconds must be 0–10, cut_shield_seconds 0–2 and link_spread 0–6.3".to_string());
        }
        if !(5.0..=170.0).contains(&b.max_seconds) || b.sudden_death_seconds < 0.0 {
            p.push("[battle] max_seconds must be 5–170 and sudden_death_seconds ≥ 0".to_string());
        }
        if !(8.0..=180.0).contains(&self.short_seconds) {
            p.push(format!("short_seconds must be 8–180 (got {})", self.short_seconds));
        }
        if !(self.seconds_per_pillar > 0.0 && self.seconds_per_pillar <= 30.0) {
            p.push(format!("seconds_per_pillar must be > 0 and ≤ 30 (got {})", self.seconds_per_pillar));
        }
        if let Some(r) = self.rebase.filter(|r| !(r.is_finite() && *r > 0.0)) {
            p.push(format!("rebase must be > 0 (got {r})"));
        }
        let hex6 = |s: &str| s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit());
        if !hex6(&self.pillar_color) {
            p.push(format!("pillar_color must look like #d9822b (got {})", self.pillar_color));
        }
        let mut secs: Vec<&PaceSection> = self.pace.iter().collect();
        secs.sort_by(|a, b| a.from.total_cmp(&b.from));
        for s in &secs {
            if !(s.from < s.to) {
                p.push(format!("[[pace]] needs from < to (got {}–{})", s.from, s.to));
            }
            if !pace_ok(s.seconds_per_year) {
                p.push(format!("[[pace]] seconds_per_year must be > 0 and ≤ 60 (got {})", s.seconds_per_year));
            }
        }
        for w in secs.windows(2) {
            if w[0].to > w[1].from {
                p.push(format!("[[pace]] sections overlap: {}–{} and {}–{}", w[0].from, w[0].to, w[1].from, w[1].to));
            }
        }
        p
    }

    pub fn load(path: &Path) -> Result<Self> {
        let s = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let cfg: VideoConfig = toml::from_str(&s).with_context(|| format!("parsing {}", path.display()))?;
        let p = cfg.problems();
        if !p.is_empty() {
            anyhow::bail!("{}: {}", path.display(), p.join("; "));
        }
        Ok(cfg)
    }
}

/// Which kind of video a week folder makes.
#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    /// Bar chart race (data.csv).
    #[default]
    Race,
    /// 3D pillar walk (pillars.csv).
    Pillars,
    /// Animated line chart comparing a few series over time (data.csv).
    Lines,
    /// Flag / capital quiz Short (quiz.csv, made by automation/quiz.py).
    Quiz,
    /// Top-10 countdown Short, #10 to #1 (pillars.csv, ranked by value).
    Countdown,
    /// Tether battle Short: a physics game between flags (battle.csv).
    Battle,
}

/// Visual look of the line chart.
#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    /// Channel theme colours.
    #[default]
    Default,
    /// Black background, neon colours with a glow.
    Neon,
}

/// Pillar colour source in the pillar walk.
#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PillarColors {
    /// One colour for every pillar: `pillar_color`.
    #[default]
    Single,
    /// Each pillar's image dominant colour, else `pillar_color`.
    Image,
}

/// Where bar colours come from.
#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BarColors {
    /// Dominant colour of the item's image, else the category palette.
    #[default]
    Image,
    /// Category palette only.
    Category,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Light,
    Dark,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ChannelConfig {
    /// Watermark / end-card name; empty = none.
    pub name: String,
    pub logo: Option<PathBuf>,
    pub theme: Theme,
    /// Overrides the theme's background colour.
    pub background: Option<String>,
    /// Overrides the theme's text colour.
    pub text: Option<String>,
    pub accent: String,
}

impl Default for ChannelConfig {
    fn default() -> Self {
        Self {
            name: String::new(),
            logo: None,
            theme: Theme::Light,
            background: None,
            text: None,
            accent: "#38bdf8".into(),
        }
    }
}

impl ChannelConfig {
    /// (background, text) hex colours after theme defaults and overrides.
    pub fn colors(&self) -> (String, String) {
        let (bg, fg) = match self.theme {
            Theme::Light => ("#ffffff", "#1f2937"),
            Theme::Dark => ("#0f172a", "#ffffff"),
        };
        (self.background.clone().unwrap_or(bg.into()), self.text.clone().unwrap_or(fg.into()))
    }

    pub fn load_or_default(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let s = std::fs::read_to_string(path)?;
        toml::from_str(&s).with_context(|| format!("parsing {}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        assert!(VideoConfig::default().problems().is_empty());
    }

    #[test]
    fn out_of_range_values_reported() {
        let bad = VideoConfig { top_n: 0, top_n_short: 50, seconds_per_year: Some(-1.0), short_seconds: 3.0, ..Default::default() };
        let p = bad.problems().join("\n");
        for key in ["top_n ", "top_n_short", "seconds_per_year", "short_seconds"] {
            assert!(p.contains(key), "missing {key} in {p}");
        }
    }

    #[test]
    fn overlapping_sections_rejected() {
        let c = VideoConfig {
            pace: vec![
                PaceSection { from: 1600.0, to: 1800.0, seconds_per_year: 0.45 },
                PaceSection { from: 1700.0, to: 1900.0, seconds_per_year: 1.0 },
            ],
            ..Default::default()
        };
        assert!(c.problems().join(" ").contains("overlap"), "{:?}", c.problems());
    }

    #[test]
    fn backwards_section_rejected() {
        let c = VideoConfig { pace: vec![PaceSection { from: 1800.0, to: 1800.0, seconds_per_year: 1.0 }], ..Default::default() };
        assert!(c.problems().join(" ").contains("from < to"), "{:?}", c.problems());
    }

    #[test]
    fn pace_toml_accepts_integers() {
        let c: VideoConfig = toml::from_str("[[pace]]\nfrom = 1600\nto = 1800\nseconds_per_year = 0.45\n").unwrap();
        assert_eq!(c.pace[0].from, 1600.0);
        assert_eq!(c.seconds_per_year, None);
    }

    #[test]
    fn style_defaults_and_parse() {
        let d = VideoConfig::default();
        assert_eq!(d.style, Style::Race);
        assert_eq!(d.seconds_per_pillar, 2.5);
        assert_eq!(d.pillar_color, "#d9822b");
        assert_eq!(d.pillar_colors, PillarColors::Single);
        let c: VideoConfig = toml::from_str("style = \"pillars\"\npillar_colors = \"image\"").unwrap();
        assert_eq!(c.style, Style::Pillars);
        assert_eq!(c.pillar_colors, PillarColors::Image);
    }

    #[test]
    fn lines_style_and_rebase_parse() {
        let n: VideoConfig = toml::from_str("look = \"neon\"").unwrap();
        assert_eq!(n.look, Look::Neon);
        assert_eq!(VideoConfig::default().look, Look::Default);
        let c: VideoConfig = toml::from_str("style = \"lines\"\nrebase = 1000").unwrap();
        assert_eq!(c.style, Style::Lines);
        assert_eq!(c.rebase, Some(1000.0));
        assert!(c.problems().is_empty());
        let bad = VideoConfig { rebase: Some(0.0), ..Default::default() };
        assert!(bad.problems().join(" ").contains("rebase"));
    }

    #[test]
    fn bad_pillar_settings() {
        let c = VideoConfig { seconds_per_pillar: 0.0, pillar_color: "orange".into(), ..Default::default() };
        let p = c.problems().join(" ");
        assert!(p.contains("seconds_per_pillar") && p.contains("pillar_color"), "{p}");
    }
}
