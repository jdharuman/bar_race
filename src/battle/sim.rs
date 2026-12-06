//! The physics: balls bounce in a circular arena, each tied to the wall by links.
//! A ball's body cuts other balls' links; a ball with no link left is out.
//! Deterministic: the same config and seed give the same fight every run.

use crate::config::BattleConfig;
use std::f32::consts::TAU;

/// Small repeatable random numbers (splitmix64): no crate, same on every machine.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    /// Uniform in lo..hi.
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * ((self.next() >> 40) as f32 / (1u64 << 24) as f32)
    }

    pub fn chance(&mut self, p: f32) -> bool {
        self.range(0.0, 1.0) < p
    }
}

pub const W: f32 = 1080.0;
/// Arena centre and inner radius.
pub const CX: f32 = 540.0;
pub const CY: f32 = 800.0;
pub const R: f32 = 480.0;
/// Seconds the video goes on after the winner is known.
pub const VICTORY_S: f32 = 3.0;
const SUBSTEPS: usize = 4;
const CONFETTI: [[u8; 3]; 5] = [[250, 204, 21], [34, 211, 238], [244, 114, 182], [163, 230, 53], [255, 255, 255]];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound {
    Bounce,
    Cut,
    Boom,
    Win,
}

/// Something to hear: when (seconds), what, and where across the screen (0 left – 1 right).
#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub t: f32,
    pub sound: Sound,
    pub pan: f32,
}

pub struct Ball {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub alive: bool,
    /// Angle on the arena wall of each link's anchor.
    pub links: Vec<f32>,
    /// Seconds since the last wall bounce (drives the squash/glow in the renderer).
    pub since_bounce: f32,
    /// Seconds since this ball last lost a link: for `cut_shield_seconds` after a
    /// cut none of its other links can be cut.
    pub since_cut: f32,
}

pub struct Particle {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub age: f32,
    pub life: f32,
    pub size: f32,
    pub color: [u8; 3],
}

/// A link that was just cut: drawn as a fading white line.
pub struct Flash {
    pub from: (f32, f32),
    pub to: (f32, f32),
    pub age: f32,
}

pub struct Sim {
    pub cfg: BattleConfig,
    /// Link and particle colour of each ball.
    pub colors: Vec<[u8; 3]>,
    pub balls: Vec<Ball>,
    pub particles: Vec<Particle>,
    pub flashes: Vec<Flash>,
    pub events: Vec<Event>,
    pub t: f32,
    /// (ball index, time it won)
    pub winner: Option<(usize, f32)>,
    /// Order the balls went out, first loser first.
    pub out: Vec<usize>,
    /// Seconds since the last wall bounce of any ball (the arena border pulses).
    pub since_bounce: f32,
    /// Seconds since the last ball went out (the screen shakes).
    pub since_boom: f32,
    rng: Rng,
}

pub fn anchor(angle: f32) -> (f32, f32) {
    (CX + R * angle.cos(), CY + R * angle.sin())
}

/// Closest point to `p` on segment a–b, and its distance to `p`.
fn closest(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> ((f32, f32), f32) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let u = if len2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let q = (a.0 + u * dx, a.1 + u * dy);
    (q, ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt())
}

impl Sim {
    pub fn new(cfg: &BattleConfig, colors: Vec<[u8; 3]>) -> Sim {
        let mut rng = Rng::new(cfg.seed);
        let r = cfg.ball_radius;
        let mut balls: Vec<Ball> = Vec::new();
        for _ in 0..colors.len() {
            // a free spot: retry until it overlaps no earlier ball
            let (mut x, mut y) = (CX, CY);
            for _ in 0..2000 {
                let (a, d) = (rng.range(0.0, TAU), (R - r * 1.5) * rng.range(0.0, 1.0).sqrt());
                (x, y) = (CX + d * a.cos(), CY + d * a.sin());
                if balls.iter().all(|b| (b.x - x).hypot(b.y - y) > 2.4 * r) {
                    break;
                }
            }
            let dir = rng.range(0.0, TAU);
            balls.push(Ball { x, y, vx: cfg.speed * dir.cos(), vy: cfg.speed * dir.sin(), alive: true, links: Vec::new(), since_bounce: 9.0, since_cut: 9.0 });
        }
        // starting links: none may already lie across another ball
        for i in 0..balls.len() {
            let me = (balls[i].x, balls[i].y);
            while balls[i].links.len() < cfg.starting_links {
                let mut a = rng.range(0.0, TAU);
                for _ in 0..200 {
                    if (0..balls.len()).all(|j| j == i || closest((balls[j].x, balls[j].y), me, anchor(a)).1 > 1.5 * r) {
                        break;
                    }
                    a = rng.range(0.0, TAU);
                }
                balls[i].links.push(a);
            }
        }
        Sim { cfg: cfg.clone(), colors, since_bounce: 9.0, since_boom: 9.0, balls, particles: Vec::new(), flashes: Vec::new(), events: Vec::new(), t: 0.0, winner: None, out: Vec::new(), rng }
    }

    pub fn finished(&self) -> bool {
        self.winner.is_some_and(|(_, at)| self.t >= at + VICTORY_S)
    }

    /// No new links from now on: the fight has to end.
    pub fn sudden_death(&self) -> bool {
        self.cfg.sudden_death_seconds > 0.0 && self.t >= self.cfg.sudden_death_seconds && self.winner.is_none()
    }

    /// Ball speed now: the configured one, rising steadily through sudden death
    /// (up to double) so the last links go quickly.
    pub fn speed(&self) -> f32 {
        let sd = self.cfg.sudden_death_seconds;
        let over = if sd > 0.0 && self.winner.is_none() { (self.t - sd).max(0.0) } else { 0.0 };
        self.cfg.speed * (1.0 + 0.07 * over).min(2.0)
    }

    /// How long a ball is safe after losing a link, now: the configured time at the
    /// first cut, shrinking steadily to nothing when sudden death starts, so the
    /// fight gets harder all the time.
    pub fn shield(&self) -> f32 {
        let (from, to) = (self.cfg.warmup_seconds, self.cfg.sudden_death_seconds);
        let left = if to > from { (1.0 - (self.t - from) / (to - from)).clamp(0.0, 1.0) } else { 1.0 };
        self.cfg.cut_shield_seconds * left
    }

    /// Seconds left of the opening, in which balls collect links and nothing is cut.
    pub fn warmup(&self) -> f32 {
        (self.cfg.warmup_seconds - self.t).max(0.0)
    }

    fn alive(&self) -> usize {
        self.balls.iter().filter(|b| b.alive).count()
    }

    fn event(&mut self, sound: Sound, x: f32) {
        self.events.push(Event { t: self.t, sound, pan: (x / W).clamp(0.0, 1.0) });
    }

    fn burst(&mut self, x: f32, y: f32, n: usize, speed: f32, color: [u8; 3]) {
        for _ in 0..n {
            let (a, s) = (self.rng.range(0.0, TAU), speed * self.rng.range(0.25, 1.0));
            let white = self.rng.chance(0.3);
            self.particles.push(Particle {
                x,
                y,
                vx: s * a.cos(),
                vy: s * a.sin(),
                age: 0.0,
                life: self.rng.range(0.35, 0.9),
                size: self.rng.range(3.0, 9.0),
                color: if white { [255, 255, 255] } else { color },
            });
        }
    }

    fn eliminate(&mut self, i: usize) {
        let (x, y) = (self.balls[i].x, self.balls[i].y);
        self.balls[i].alive = false;
        self.balls[i].links.clear();
        self.out.push(i);
        let color = self.colors[i];
        self.burst(x, y, 90, 900.0, color);
        self.since_boom = 0.0;
        self.event(Sound::Boom, x);
    }

    /// Advance one video frame.
    pub fn step(&mut self, dt: f32) {
        for _ in 0..SUBSTEPS {
            self.substep(dt / SUBSTEPS as f32);
        }
        for p in &mut self.particles {
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            p.vx *= 0.94;
            p.vy = p.vy * 0.94 + 900.0 * dt;
            p.age += dt;
        }
        self.particles.retain(|p| p.age < p.life);
        for f in &mut self.flashes {
            f.age += dt;
        }
        self.flashes.retain(|f| f.age < 0.25);
        for b in &mut self.balls {
            b.since_bounce += dt;
            b.since_cut += dt;
        }
        self.since_bounce += dt;
        self.since_boom += dt;
        // confetti over the arena while the winner is celebrated
        if self.winner.is_some() {
            for _ in 0..3 {
                let (x, k) = (self.rng.range(CX - R, CX + R), self.rng.range(0.0, CONFETTI.len() as f32) as usize);
                self.particles.push(Particle {
                    x,
                    y: CY - R - 40.0,
                    vx: self.rng.range(-120.0, 120.0),
                    vy: self.rng.range(200.0, 700.0),
                    age: 0.0,
                    life: self.rng.range(1.0, 1.8),
                    size: self.rng.range(5.0, 11.0),
                    color: CONFETTI[k.min(CONFETTI.len() - 1)],
                });
            }
        }
        // nobody may stall the video: at the time limit the ball with the most links wins
        if self.winner.is_none() && self.cfg.max_seconds > 0.0 && self.t >= self.cfg.max_seconds {
            let best = (0..self.balls.len()).filter(|&i| self.balls[i].alive).max_by_key(|&i| self.balls[i].links.len());
            for i in 0..self.balls.len() {
                if self.balls[i].alive && Some(i) != best {
                    self.eliminate(i);
                }
            }
        }
        if self.winner.is_none() && self.alive() == 1 {
            let w = self.balls.iter().position(|b| b.alive).unwrap();
            self.winner = Some((w, self.t));
            let (x, y, color) = (self.balls[w].x, self.balls[w].y, self.colors[w]);
            self.burst(x, y, 60, 700.0, color);
            self.event(Sound::Win, W / 2.0);
        }
    }

    fn substep(&mut self, dt: f32) {
        self.t += dt;
        let (r, n) = (self.cfg.ball_radius, self.balls.len());
        let speed = self.speed();
        let spawn = !self.sudden_death();
        let per_bounce = self.cfg.links_per_bounce + self.cfg.links_per_opponent * self.alive().saturating_sub(1);
        // move, bounce off the wall
        for i in 0..n {
            if !self.balls[i].alive {
                continue;
            }
            let b = &mut self.balls[i];
            b.x += b.vx * dt;
            b.y += b.vy * dt;
            let (dx, dy) = (b.x - CX, b.y - CY);
            let d = dx.hypot(dy);
            if d + r <= R || d == 0.0 {
                continue;
            }
            let (nx, ny) = (dx / d, dy / d);
            b.x = CX + nx * (R - r);
            b.y = CY + ny * (R - r);
            let vn = b.vx * nx + b.vy * ny;
            if vn <= 0.0 {
                continue;
            }
            b.vx -= 2.0 * vn * nx;
            b.vy -= 2.0 * vn * ny;
            // a ball pinned to the wall by another must not collect links every step
            let fresh = b.since_bounce > 0.12;
            b.since_bounce = 0.0;
            let hit = ny.atan2(nx);
            if !fresh {
                continue;
            }
            if spawn {
                // the bounce point and wall points next to it
                let k = (0..per_bounce).len() as f32;
                for j in 0..per_bounce {
                    b.links.push(hit + (j as f32 - (k - 1.0) / 2.0) * (self.cfg.link_spread / (k - 1.0).max(1.0)));
                }
            }
            let (px, py) = anchor(hit);
            let color = self.colors[i];
            self.burst(px, py, 6, 260.0, color);
            self.since_bounce = 0.0;
            self.event(Sound::Bounce, px);
        }
        // ball against ball: equal masses swap the speed along the line between them
        for i in 0..n {
            for j in i + 1..n {
                if !(self.balls[i].alive && self.balls[j].alive) {
                    continue;
                }
                let (dx, dy) = (self.balls[j].x - self.balls[i].x, self.balls[j].y - self.balls[i].y);
                let d = dx.hypot(dy);
                if d >= 2.0 * r || d == 0.0 {
                    continue;
                }
                let (nx, ny) = (dx / d, dy / d);
                let push = (2.0 * r - d) / 2.0;
                let rel = (self.balls[j].vx - self.balls[i].vx) * nx + (self.balls[j].vy - self.balls[i].vy) * ny;
                let (a, b) = {
                    let (lo, hi) = self.balls.split_at_mut(j);
                    (&mut lo[i], &mut hi[0])
                };
                a.x -= nx * push;
                a.y -= ny * push;
                b.x += nx * push;
                b.y += ny * push;
                if rel < 0.0 {
                    a.vx += rel * nx;
                    a.vy += rel * ny;
                    b.vx -= rel * nx;
                    b.vy -= rel * ny;
                }
            }
        }
        // constant energy: every ball keeps the configured speed
        for b in self.balls.iter_mut().filter(|b| b.alive) {
            let v = b.vx.hypot(b.vy);
            if v > 0.0 {
                b.vx *= speed / v;
                b.vy *= speed / v;
            }
        }
        if self.winner.is_some() || self.warmup() > 0.0 {
            return;
        }
        // a ball's body cuts the links of the others
        let mut cuts: Vec<(usize, f32, (f32, f32))> = Vec::new();
        let shield_s = self.shield();
        let shield = shield_s > 0.0;
        for a in 0..n {
            if !self.balls[a].alive {
                continue;
            }
            let pa = (self.balls[a].x, self.balls[a].y);
            for b in 0..n {
                if a == b || !self.balls[b].alive || self.balls[b].since_cut < shield_s {
                    continue;
                }
                let pb = (self.balls[b].x, self.balls[b].y);
                for &angle in &self.balls[b].links {
                    let (q, d) = closest(pa, pb, anchor(angle));
                    // one link per ball at a time: the shield starts with the first cut
                    if d < r && !cuts.iter().any(|c| c.0 == b && (shield || c.1 == angle)) {
                        cuts.push((b, angle, q));
                    }
                }
            }
        }
        for (b, angle, q) in cuts {
            let Some(k) = self.balls[b].links.iter().position(|&l| l == angle) else { continue };
            self.balls[b].links.swap_remove(k);
            self.balls[b].since_cut = 0.0;
            self.flashes.push(Flash { from: (self.balls[b].x, self.balls[b].y), to: anchor(angle), age: 0.0 });
            let color = self.colors[b];
            self.burst(q.0, q.1, 5, 320.0, color);
            self.event(Sound::Cut, q.0);
        }
        // out with no link left; the last ball standing is never taken out
        for i in 0..n {
            if self.balls[i].alive && self.balls[i].links.is_empty() && self.alive() > 1 {
                self.eliminate(i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(seed: u64) -> Sim {
        let cfg = BattleConfig { seed, ..Default::default() };
        let mut s = Sim::new(&cfg, vec![[200, 50, 50]; 6]);
        while !s.finished() {
            s.step(1.0 / 60.0);
        }
        s
    }

    #[test]
    fn same_seed_same_fight() {
        let (a, b) = (run(3), run(3));
        assert_eq!(a.winner.unwrap().0, b.winner.unwrap().0);
        assert_eq!(a.events.len(), b.events.len());
        assert_eq!(a.t, b.t);
    }

    #[test]
    fn one_winner_within_the_time_limit() {
        for seed in 0..8 {
            let s = run(seed);
            let (w, at) = s.winner.unwrap();
            assert!(s.balls[w].alive);
            assert_eq!(s.balls.iter().filter(|b| b.alive).count(), 1);
            assert_eq!(s.out.len(), s.balls.len() - 1);
            assert!(at <= s.cfg.max_seconds + 0.1, "seed {seed}: {at}");
            assert!((s.t - at - VICTORY_S).abs() < 0.05);
        }
    }

    #[test]
    fn balls_stay_inside_and_keep_their_speed() {
        let cfg = BattleConfig::default();
        let mut s = Sim::new(&cfg, vec![[200, 50, 50]; 6]);
        for _ in 0..600 {
            s.step(1.0 / 60.0);
            for b in s.balls.iter().filter(|b| b.alive) {
                assert!((b.x - CX).hypot(b.y - CY) <= R - cfg.ball_radius + 0.5);
                assert!((b.vx.hypot(b.vy) - s.speed()).abs() < 0.5);
            }
        }
    }

    #[test]
    fn a_wall_bounce_adds_links_and_a_crossing_cuts_one() {
        let cfg = BattleConfig { warmup_seconds: 0.0, ..Default::default() };
        let mut s = Sim::new(&cfg, vec![[200, 50, 50]; 2]);
        // ball 0 flies right into the wall, far from ball 1
        s.balls[0] = Ball { x: CX + 300.0, y: CY, vx: cfg.speed, vy: 0.0, alive: true, links: vec![3.0], since_bounce: 9.0, since_cut: 9.0 };
        s.balls[1] = Ball { x: CX - 300.0, y: CY - 200.0, vx: 0.0, vy: -cfg.speed, alive: true, links: vec![3.5, 3.6], since_bounce: 9.0, since_cut: 9.0 };
        for _ in 0..30 {
            s.step(1.0 / 60.0);
        }
        assert_eq!(s.balls[0].links.len(), 1 + cfg.links_per_bounce);
        assert!(s.events.iter().any(|e| e.sound == Sound::Bounce));
        // a link of ball 1 laid right across ball 0 is cut at once
        let through = (s.balls[0].y - CY).atan2(s.balls[0].x - CX);
        let before = s.balls[1].links.len();
        s.balls[1].links.push(through);
        let far_side = (CX - (s.balls[0].x - CX), CY - (s.balls[0].y - CY));
        (s.balls[1].x, s.balls[1].y) = far_side;
        s.step(1.0 / 60.0);
        assert!(!s.balls[1].links.contains(&through));
        assert!(s.balls[1].links.len() <= before);
        assert!(s.events.iter().any(|e| e.sound == Sound::Cut));
    }
}
