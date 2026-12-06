//! Sound design: short effects cued by the renderer (new leader, event pop-up, quiz
//! countdown…) mixed over the music, with the music ducking under each effect and
//! the whole mix normalised to YouTube's loudness (-14 LUFS).
//!
//! Every effect is synthesised by ffmpeg's own sources (sine/noise + envelopes), so
//! there is no sample file and nothing to license.

use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sfx {
    /// Deep cinematic hit: intro, final result.
    Boom,
    /// Air sweep: something moves in (race starts, next pillar, next question).
    Whoosh,
    /// Two-note chime: new #1, correct answer.
    Ding,
    /// Clock tick: quiz countdown.
    Tick,
    /// Soft pop: a caption or button appears.
    Pop,
    /// Rising noise: tension before the final reveal.
    Riser,
}

impl Sfx {
    /// ffmpeg source (mono) of the `i`-th cue of this kind; its length is part of the
    /// source. Chimes, pops and whooshes rotate through three variants so a video
    /// never plays the exact same sound over and over.
    fn source(self, i: usize) -> String {
        let v = i % 3;
        match self {
            Sfx::Boom => "aevalsrc='0.9*sin(2*PI*(45*t+3.6*(1-exp(-25*t))))*exp(-3.5*t)+0.25*(2*random(1)-1)*exp(-40*t)':s=48000:d=1.4".into(),
            Sfx::Ding => {
                let (a, b) = [(1318.5, 1975.5), (1174.7, 1760.0), (1568.0, 2349.3)][v];
                format!("aevalsrc='0.32*sin(2*PI*{a}*t)*exp(-3*t)+0.14*sin(2*PI*{}*t)*exp(-5*t)+0.3*gte(t,0.09)*sin(2*PI*{b}*(t-0.09))*exp(-3*(t-0.09))':s=48000:d=1.6", a * 2.0)
            }
            Sfx::Tick => "aevalsrc='0.5*sin(2*PI*1700*t)*exp(-70*t)+0.25*sin(2*PI*3400*t)*exp(-110*t)':s=48000:d=0.12".into(),
            Sfx::Pop => {
                let f = [250, 300, 215][v];
                format!("aevalsrc='0.6*sin(2*PI*({f}*t+30*(1-exp(-30*t))))*exp(-16*t)':s=48000:d=0.35")
            }
            Sfx::Whoosh => {
                let (seed, f) = [(7, 1100), (11, 850), (23, 1400)][v];
                format!("anoisesrc=d=0.7:c=pink:a=0.5:seed={seed}:r=48000,bandpass=f={f}:width_type=h:w=1400,afade=t=in:d=0.3:curve=qsin,afade=t=out:st=0.3:d=0.4:curve=qsin")
            }
            Sfx::Riser => "anoisesrc=d=2.2:c=white:a=0.35:seed=3:r=48000,highpass=f=1500,lowpass=f=9000,afade=t=in:d=2.1:curve=exp,afade=t=out:st=2.1:d=0.1".into(),
        }
    }

    fn gain(self) -> f32 {
        match self {
            Sfx::Boom => 0.8,
            Sfx::Whoosh => 0.6,
            Sfx::Ding => 0.55,
            Sfx::Tick => 0.35,
            Sfx::Pop => 0.5,
            Sfx::Riser => 0.35,
        }
    }

    /// Two cues of the same kind closer than this are one (a lead that flips back and
    /// forth must not ring like a doorbell).
    fn min_gap(self) -> f64 {
        match self {
            Sfx::Boom => 1.0,
            Sfx::Whoosh => 0.4,
            Sfx::Ding => 1.5,
            Sfx::Tick => 0.2,
            Sfx::Pop => 0.5,
            Sfx::Riser => 3.0,
        }
    }
}

/// Effect cues in seconds from the start of the video.
#[derive(Debug, Default, Clone)]
pub struct Cues {
    by_kind: BTreeMap<Sfx, Vec<f64>>,
}

impl Cues {
    pub fn add(&mut self, t: f64, s: Sfx) {
        let list = self.by_kind.entry(s).or_default();
        if t < 0.0 || list.iter().any(|&u| (u - t).abs() < s.min_gap()) {
            return;
        }
        list.push(t);
    }

    #[cfg(test)]
    pub fn times(&self, s: Sfx) -> Vec<f64> {
        self.by_kind.get(&s).cloned().unwrap_or_default()
    }

    /// ffmpeg -filter_complex for `duration` seconds: music from input `music` (an
    /// input label like "1:a", None = silence) plus the cues, output label [aout].
    /// `track` is an input holding a finished effects track (the battle's own
    /// sounds): mixed in as it is, the music does not dip under it.
    pub fn filter(&self, music: Option<&str>, track: Option<&str>, duration: f64) -> String {
        let d = duration.max(0.1);
        let mut g = Vec::new();
        match music {
            Some(m) => g.push(format!(
                "[{m}]aformat=sample_rates=48000:channel_layouts=stereo,atrim=0:{d:.3},asetpts=PTS-STARTPTS,\
                 afade=t=in:d=1.5,afade=t=out:st={:.3}:d=2.5,volume=0.85[mus]",
                (d - 2.5).max(0.0)
            )),
            None => g.push(format!("anullsrc=r=48000:cl=stereo,atrim=0:{d:.3}[mus]")),
        }
        let mut fx = Vec::new();
        for (kind, times) in &self.by_kind {
            if times.is_empty() {
                continue;
            }
            let k = format!("{kind:?}").to_lowercase();
            // one source per cue: asplit + adelay of one source deadlocks ffmpeg
            for (i, t) in times.iter().enumerate() {
                let ms = (t * 1000.0).round() as u64;
                g.push(format!(
                    "{},aformat=sample_rates=48000:channel_layouts=stereo,volume={},adelay={ms}:all=1[{k}{i}]",
                    kind.source(i),
                    kind.gain()
                ));
                fx.push(format!("[{k}{i}]"));
            }
        }
        let master = "loudnorm=I=-14:TP=-1.5:LRA=11,aresample=48000[aout]";
        if let Some(t) = track {
            // the track is busy all the time: quieter music under it instead of ducking
            g.push(format!("[{t}]aformat=sample_rates=48000:channel_layouts=stereo,apad,atrim=0:{d:.3}[trk]"));
            g.push("[mus]volume=0.45[musq]".into());
            g.push(format!("[musq][trk]{}amix=inputs={}:normalize=0:duration=first,{master}", fx.concat(), 2 + fx.len()));
        } else if fx.is_empty() {
            g.push(format!("[mus]{master}"));
        } else {
            g.push(format!(
                "{}amix=inputs={}:normalize=0:duration=longest,apad,atrim=0:{d:.3},asplit=2[fxa][fxsc]",
                fx.concat(),
                fx.len()
            ));
            // music dips under each effect, then comes back
            g.push("[mus][fxsc]sidechaincompress=threshold=0.03:ratio=6:attack=5:release=300[duck]".into());
            g.push(format!("[duck][fxa]amix=inputs=2:normalize=0:duration=first,{master}"));
        }
        g.join(";")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_cues_of_one_kind_merge() {
        let mut c = Cues::default();
        c.add(5.0, Sfx::Ding);
        c.add(5.5, Sfx::Ding);
        c.add(7.0, Sfx::Ding);
        c.add(5.1, Sfx::Whoosh);
        assert_eq!(c.times(Sfx::Ding), vec![5.0, 7.0]);
        assert_eq!(c.times(Sfx::Whoosh), vec![5.1]);
    }

    #[test]
    fn filter_mixes_music_and_effects() {
        let mut c = Cues::default();
        c.add(0.0, Sfx::Boom);
        c.add(2.5, Sfx::Tick);
        c.add(3.5, Sfx::Tick);
        let f = c.filter(Some("1:a"), None, 30.0);
        assert!(f.contains("[1:a]aformat"));
        assert!(f.contains("adelay=3500:all=1[tick1]"));
        // the second and third chime are not the first one again
        let mut d = Cues::default();
        for t in [1.0, 5.0, 9.0] {
            d.add(t, Sfx::Ding);
        }
        let g = d.filter(None, None, 12.0);
        assert!(g.contains("1318.5") && g.contains("1174.7") && g.contains("1568"));
        assert!(!f.contains("asplit=2[tick"));
        assert!(f.contains("sidechaincompress"));
        assert!(f.contains("amix=inputs=3"));
        assert!(f.ends_with("[aout]"));
    }

    #[test]
    fn filter_with_an_effects_track() {
        let f = Cues::default().filter(Some("1:a"), Some("2:a"), 20.0);
        assert!(f.contains("[2:a]aformat") && f.contains("[musq][trk]amix=inputs=2"));
        assert!(!f.contains("sidechain"));
        assert!(f.ends_with("[aout]"));
    }

    #[test]
    fn filter_without_effects_or_music() {
        let f = Cues::default().filter(None, None, 10.0);
        assert!(f.starts_with("anullsrc"));
        assert!(!f.contains("sidechain"));
        assert!(f.contains("loudnorm=I=-14"));
    }
}
