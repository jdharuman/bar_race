use crate::sound::{Cues, Sfx};
use anyhow::{bail, Context, Result};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

#[derive(Debug, Clone)]
pub struct AudioSpec {
    pub path: PathBuf,
    pub duration: f64,
}

/// Frames go to a silent temp video while rendering; `finish` mixes the music and
/// the sound-effect cues and writes the final file (video stream copied, not re-encoded).
pub struct Encoder {
    child: Child,
    stdin: Option<ChildStdin>,
    out: PathBuf,
    tmp: PathBuf,
    audio: Option<AudioSpec>,
    cues: Cues,
    /// A finished effects track (WAV) mixed over the music.
    track: Option<PathBuf>,
    fps: u32,
    frames: u64,
}

impl Encoder {
    pub fn start(out: &Path, w: u32, h: u32, fps: u32, audio: Option<AudioSpec>) -> Result<Encoder> {
        let tmp = out.with_extension("video.mp4");
        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-hide_banner", "-loglevel", "error", "-y"])
            .args(["-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{w}x{h}"), "-r", &fps.to_string(), "-i", "-"])
            .args(["-c:v", "libx264", "-preset", "medium", "-crf", "18", "-pix_fmt", "yuv420p"])
            .arg(&tmp)
            .stdin(Stdio::piped());
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => bail!("ffmpeg not found on PATH"),
            Err(e) => return Err(e).context("starting ffmpeg"),
        };
        let stdin = child.stdin.take();
        Ok(Encoder { child, stdin, out: out.to_path_buf(), tmp, audio, cues: Cues::default(), track: None, fps, frames: 0 })
    }

    /// Mix this finished effects track (a WAV made by the caller) into the sound.
    pub fn set_track(&mut self, wav: PathBuf) {
        self.track = Some(wav);
    }

    pub fn write_frame(&mut self, rgba: &[u8]) -> Result<()> {
        self.frames += 1;
        self.stdin.as_mut().unwrap().write_all(rgba).context("ffmpeg stopped accepting frames")
    }

    /// Seconds into the video of the frame about to be written.
    pub fn now(&self) -> f64 {
        self.frames as f64 / self.fps as f64
    }

    /// Play `s` at the frame about to be written.
    pub fn cue(&mut self, s: Sfx) {
        let t = self.now();
        self.cues.add(t, s);
    }

    /// Play `s` at `t` seconds (may be in the past, e.g. a riser before a moment).
    pub fn cue_at(&mut self, t: f64, s: Sfx) {
        self.cues.add(t, s);
    }

    pub fn finish(mut self) -> Result<()> {
        drop(self.stdin.take());
        let status = self.child.wait()?;
        if !status.success() {
            bail!("ffmpeg failed ({status})");
        }
        let duration = self.audio.as_ref().map(|a| a.duration).unwrap_or(self.frames as f64 / self.fps as f64);
        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]).arg(&self.tmp);
        let music = match &self.audio {
            Some(a) => {
                cmd.args(["-stream_loop", "-1", "-i"]).arg(&a.path);
                Some("1:a")
            }
            None => None,
        };
        let track = self.track.as_ref().map(|t| {
            cmd.arg("-i").arg(t);
            if music.is_some() { "2:a" } else { "1:a" }
        });
        let graph = self.cues.filter(music, track, duration);
        if std::env::var_os("BARRACE_AUDIO_DEBUG").is_some() {
            std::fs::write(self.out.with_extension("graph.txt"), &graph).ok();
        }
        cmd.args(["-filter_complex", &graph, "-map", "0:v", "-map", "[aout]"])
            .args(["-c:v", "copy", "-c:a", "aac", "-b:a", "192k", "-t", &format!("{duration:.3}"), "-movflags", "+faststart"])
            .arg(&self.out);
        let mux = cmd.output().context("starting ffmpeg (audio mix)")?;
        if !mux.status.success() {
            bail!("ffmpeg audio mix failed: {}", String::from_utf8_lossy(&mux.stderr).trim());
        }
        std::fs::remove_file(&self.tmp).ok();
        if let Some(t) = &self.track {
            std::fs::remove_file(t).ok();
        }
        Ok(())
    }
}
