# Music credits

All tracks are released under **CC0 1.0 (public domain dedication)**: free to use,
modify and monetise, no attribution required. Credits are listed anyway.
Files were loudness-normalised (−16 LUFS) and re-encoded to 160 kbps MP3.
Downloaded 2026-11-21; the licence was checked on each page (CC0 was the only
licence listed).

| File | Title | Author | Source |
|---|---|---|---|
| `the-rush.mp3` | The Rush | tebruno99 | https://opengameart.org/content/the-rush |
| `determined-pursuit.mp3` | Determined Pursuit (epic orchestra loop) | Emma_MA | https://opengameart.org/content/determined-pursuit-epic-orchestra-loop |
| `new-sunrise.mp3` | New Sunrise | nene | https://opengameart.org/content/new-sunrise |
| `epic-rock-battle.mp3` | JRPG Epic Rock Battle Theme #1 | HydroGene | https://opengameart.org/content/jrpg-epic-rock-battle-theme-1 |

Add your own tracks to this folder (mp3/m4a/wav/ogg/flac). Without
`music = "..."` in `video.toml` or `--music`, each video picks one by title.

## A mood per style

Tracks in `music/<style>/` (`race`, `pillars`, `lines`, `quiz`) are used for
that style first; the tracks in this folder are the fallback. Suggested moods:
race and pillars = driving/epic, lines (stocks) = tense/building, quiz =
upbeat and light (the ticks and chimes sit on top).

Good free sources: the **YouTube Audio Library** (Studio → Audio Library,
filter "No attribution required": made for YouTube, no Content ID claims),
OpenGameArt and Free Music Archive tracks marked **CC0**. Record each new
track in the table above with its licence.

Sound effects (hits, whooshes, chimes, ticks, risers) are synthesised by the
renderer (`src/sound.rs`): no files, nothing to license.
