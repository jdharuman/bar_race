# Daily automation — runbook

Every day at 02:00, n8n runs `automation/daily.py run`. It makes the video for
the **first row** of `topics.csv` and uploads it to YouTube as **private**,
then sends a Telegram message with the links (or the error). You watch, then
publish by hand in YouTube Studio, unless scheduled publishing is on (below).

**Scheduled publishing** (`BARRACE_PUBLISH=on` in `~/.config/barrace/env`):
each new upload is still private but gets a go-live time, so YouTube makes it
public by itself. Times are on the hour, 08:00–23:00 local time, every
`BARRACE_PUBLISH_EVERY` hours (default 3) after the last one given out
(`videos/.publish.json`): a 02:00 run of 6 Shorts goes live at 08, 11, 14,
17, 20 and 23. More Shorts than slots push the queue into the next day. The
Telegram message says "🗓 Scheduled … goes public <time>"; to stop one, set it
to Private in YouTube Studio before then. Remove the line to go back to
private-only. It never changes videos already uploaded.

```
topics.csv row 1 ─ pick ─ research (Claude) ─ render (barrace) ─ upload (private) ─ finish ─ Telegram
                    │                                                               │
                    videos/YYYY-MM-DD-<slug>/                     row moves to topics_done.csv
```

Setting it up on a new machine: open Claude Code in the repo and say
"set up barrace automation". It follows `.claude/skills/barrace-setup/SKILL.md`.

## The topic list

`topics.csv` (repo root, not in git; setup copies the 365-day list
`topics.plan.csv` into it, `topics.example.csv` shows the format):

```csv
style,title,youtube_url,comment
race,Largest Economies by GDP,,
pillars,Highest Paid NBA Player by Season,https://www.youtube.com/watch?v=q9EjG56OjN4,
race,,https://www.youtube.com/watch?v=gyHSFZ4fIh4,
```

| column | meaning |
|---|---|
| `style` | `race` (bar chart race), `pillars` (3D pillar walk) `stocks` (line chart: $1,000 invested in 2–3 companies; title = the companies, e.g. `Apple vs Microsoft vs Nvidia`) or `compare` (line chart of 2–3 things over time, e.g. `Messi vs Ronaldo career goals`) |
| `title` | the topic in your words |
| `youtube_url` | optional reference video; used only to learn the topic, never copied |
| `comment` | empty for a new topic; for a redo, what was wrong |
| `look` | optional; `neon` = black background with glowing colours (line charts: stocks, compare), empty = light. Older files without this column still work. |
| `theme` | optional weekly theme: `sports` (Mon), `india` (Tue), `economy` (Wed), `earth` (Thu), `tech` (Fri), `history` (Sat), `people` (Sun). Also the playlist the videos go in. |

The run always takes the **top row**. Reorder rows to change what comes next.
Finished rows move to `topics_done.csv` with the folder, status, video ids and
any error.

## Pictures in the charts

Each bar or pillar shows a picture of the item itself: a photo of the person,
building, car, painting or city. Flags are only for countries and national
teams. The research agent finds photos with `automation/images.py` (Wikidata's
picture of the item, accepted only with a free Commons licence, checked in
code). Each download is credited in `images/credits.csv` in the video folder
and in the description. A blank tile with letters means no free picture
exists; the agent lists those in `research_notes.md` and aims for pictures on
at least 90% of items. By hand:

```
uv run --project automation automation/images.py search "Burj Khalifa"
uv run --project automation automation/images.py get Q12495 videos/<folder>/images/burj-khalifa
```

## Reviewing and fixing a video

1. The Telegram message has the Studio link for the Short (and the main video
   when `BARRACE_MAIN=on`).
2. Good: in Studio, set visibility to Public (or schedule it).
3. Wrong: add the same topic again **at the top** of `topics.csv` with a
   comment, e.g.
   `race,Largest Economies by GDP,,"India missing before 1990; Japan 1995 value too high"`.
   The next run copies the previous folder, fixes what the comment says, and
   uploads a new private Short. Delete the old private videos in Studio.
4. A failed run (❌ message): fix the cause if it's setup (see below), then put
   the row back at the top **without a comment**. The retry continues in the
   same folder and skips the steps that already worked, so a half-finished
   upload never uploads twice. If you don't, the next day's run moves on to
   the next row.

Want it now instead of 02:00? In n8n, open "barrace daily video" → "Execute
workflow", or on the machine:
`cd ~/barrace && uv run --project automation automation/daily.py run`.

## Nightly slots, weekly themes and the YouTube quota

**Shorts only.** Since 2026-11-23 the nightly run and Telegram requests make
and upload only the 9:16 Short (the 16:9 main videos got no views). The graph
research is unchanged, so `BARRACE_MAIN=on` in `~/.config/barrace/env` brings
the main video and thumbnail back for every new video.

Each night first makes one graph Short per slot: **race**, then **pillars**.
The **lines** slot (`stocks` / `compare`) is off since 2026-11-26: its Shorts drew
the fewest views (77–174, except famous names like Apple vs Nvidia), so its
quota goes to quizzes. Make famous-brand comparisons on demand with `/new`, or
set `BARRACE_SLOTS=race,pillars,lines` in the env file to bring the slot back.
Each slot takes the
first topic of its kind whose `theme` is today's theme, else the first one
without a theme, else the first one of that kind. A slot with no topic is
skipped (one Telegram note). The success message names the playlist
(`Playlist: Sports`); add the videos to it in Studio. If research finds no
trustworthy data, the slot tries up to two more topics.

Then **quiz Shorts fill the quota that is left**: one after another while the
day still has 1,600 units, so 4 a night at 10,000 (2 graph Shorts + 4 quizzes =
9,600) and 23 at 40,000. When `topics.csv` has no quiz row, the run appends the
next generated title (`quiz.next_title`: about 3 flag quizzes per capital
quiz, never the same set as one of the last 4, then the set whose countries
have been used least, numbered after the highest number so far), so quizzes
never run out. Capital quizzes for Africa and Indian States drew single-digit
views and are no longer generated (they still work as a request). A failing quiz stops the quizzes for that night. `BARRACE_QUIZ=off` in
the env file turns them off.

YouTube gives the API project **10,000 units a day** (reset at midnight
Pacific, 09:00 in Berlin). A Short costs 1,600 (a main video another 1,600
plus 50 for its thumbnail). The run keeps a ledger in
`videos/.quota.json` and never starts an upload the day can't cover: the
video is made, the message says "⏳ upload waiting", and it uploads first
thing in the next run. Telegram requests use the same day's quota, so a
request in the evening (Berlin) leaves fewer quizzes for the night. A
Telegram request made when the quota is used up is **not** queued: the bot
sends the Short plus its title, description, tags and translated titles, you
upload it by hand, and `requests_done.csv` records it as `manual`. When
Google raises the quota, set `BARRACE_QUOTA=<new limit>` in
`~/.config/barrace/env` and `systemctl --user restart n8n barrace-bot`; the
extra units become extra quiz Shorts. `/status` in the bot shows today's use.

**Channel stats (read-only).** `daily.py auth-stats` is a separate one-time
login (`youtube_stats_token.json`, read-only scopes; the upload login stays
upload-only). `daily.py stats --days 7 [--out file.json]` then prints channel
totals, every upload's lifetime views and likes, and from YouTube Analytics
(enable "YouTube Analytics API" in the Cloud project) per-video views, average
% viewed and subscribers, views per day and traffic sources. Analytics lags
1–2 days.

**Translated titles.** Every Short is uploaded with its title in German,
French, Italian, Spanish, Dutch and Polish as well (YouTube shows each viewer
the one for their language; the description stays English). Quiz titles are
translated in code (`quiz.LOCAL_TITLE`); for graph Shorts the research agent
writes them into `metadata.json` (`short.localizations`). If YouTube ever
rejects the translations, the upload is retried without them.

**Europe test (28 Nov – 4 Dec 2026).** Europe gives about 46% of views
(Germany first), and Europeans watch charts on money, cars, F1, football and
record buildings, while flag quizzes reach Asia. For one week European topics,
matched to each night's theme, are pinned (their `comment` starts with
`pin:`: a pinned row runs before every other row of its theme, so growth
reviews and scout ideas can't push it back, and growth reviews never drop it), and the stock/compare
slot is on (`BARRACE_SLOTS=race,pillars,lines` in the env file, so 3 quizzes
instead of 4). European stock Shorts are in euros ("€1,000 in …"). After
4 Dec: compare the 2-day views reports, then remove that `BARRACE_SLOTS` line
(or keep it) and restart n8n and the bot.

**Views after 2 days (automatic).** At the end of each nightly run, Telegram
gets the view counts of the Shorts uploaded two nights earlier, the batch
total, and the totals of up to 7 earlier batches at the same age (kept in
`videos/growth/views.csv`), and says which are still private. It uses the
read-only stats login and 3 API units; `daily.py views` runs it by hand.

**Weekly growth review (automatic).** Every Sunday 19:00 (n8n "barrace weekly
growth review", `daily.py growth`) and on demand with `/grow [question]` in the
bot: code pulls 28 days of stats (views, % viewed, countries, age/gender,
subscribed vs not, traffic) and precomputes the tables; a Claude run
(`.claude/skills/barrace-growth`) reads them plus current trends and writes a
plan. Only three kinds of change are applied, each checked in code, and
**applied right away**: ⬆️ promote existing topics (move to the top), ➕ add up
to 5 new topics (checked like trend-scout ideas), ➖ drop up to 10 weak topics
(kept in `videos/growth/dropped.csv`). Telegram gets the report, subscriber
tips and the change list with **↩️ Undo** (removes the added topics and puts
the dropped ones back). It never changes anything on YouTube. Each run's
inputs, plan and log are in `videos/growth/<time>/`.

**Topic history (auto-commit).** Every change to the topic lists is committed
to a separate local git repo, `~/barrace-state` (`BARRACE_STATE` to move it):
after each nightly run, Telegram request, growth review, its Undo, and each
trend-scout ✅. It holds `topics.csv`, `topics_done.csv`, `requests_done.csv`
and `dropped.csv`; the code repo never gets them (CLAUDE.md rule 2) and the
state repo is never pushed. See what changed with `git -C ~/barrace-state log
-p topics.csv`; restore a version with
`git -C ~/barrace-state show <commit>:topics.csv > topics.csv`.

## Flag and capital quizzes

A row `quiz,"Guess the Flag: Europe #3"` needs no research and no Claude:
`automation/quiz.py` builds 10 questions from `automation/quiz_data/`
(Wikidata, CC0; see its README) and downloads the flags from flagcdn.com
(public domain, cached in `videos/flagcache/`). Each question shows the flag
(or the country / state name), four answers and a 3-second countdown ring;
then the answer turns green with a one-line fact (the capital). The Short
ends with "comment your score". Length about 56 s.

Titles: `Guess the Flag: <set> #<n>` with set Europe, Asia, Africa, Americas,
Oceania and Islands, World Mix, Easy Mode, Hard Mode or Look-Alikes, and
`Guess the Capital: <set> #<n>` with World, Europe, Asia, Africa or Indian
States. `#n` walks through a fixed order of the set, so #1, #2, … show every
country once before any repeats; the same title always gives the same quiz.
A title outside these sets is rejected when the run starts. To make one by
hand (from the repo root):

```sh
(cd automation && uv run python -c "import quiz, pathlib; quiz.generate(pathlib.Path('..'), pathlib.Path('../videos/x'), 'Guess the Flag: Asia #1')")
target/release/barrace render videos/x --format short
```

## The topic plan and the weekly trend scout

`topics.plan.csv` (in git) is a full year: about 370 topics each for race,
pillars and line charts, 53 per weekly theme, plus 365 quiz rows (`Guess the
Flag: Europe #3` …; made after the graph Shorts while quota is left, see above). Setup copies it to `topics.csv`; after that `topics.csv` is the
live queue (edit it freely).

**Trend scout:** every Monday 08:00 the n8n workflow "barrace weekly trend
scout" runs `daily.py scout`: a sandboxed Claude run searches the news for
timely topics (upcoming tournaments, releases, new data) and proposes up to
5. Each arrives in Telegram with **✅ Add / ❌ Skip**; ✅ puts it at the top of
`topics.csv`, so it is made on its theme's next day. Proposals are checked
like any topics row and never repeat a planned or done title. Files:
`videos/scout/<date>.json` (+ `.log`).

## One-off videos from Telegram

The `barrace-bot` service (`automation/bot.py`) lets you order an extra video
from the Telegram bot, independent of `topics.csv`:

1. Send `/new` to the bot. Tap a style, type a title, optionally send a YouTube
   link (topic hint only) and notes for the research, then tap **Make now**.
2. It runs `daily.py request …`: same research → render → private upload, in
   `videos/<date>-req-<slug>/`. It never reads or changes `topics.csv` or
   `topics_done.csv`; requests are logged in `requests_done.csv`.
3. You get the same ✅/❌ message with Studio links. `/retry` resumes the last
   failed request (finished steps are skipped). `/status` says what is running.
   `/topics` shows what the next 02:00 run will make (each slot's topic and the
   quizzes the quota leaves room for) and how many topics are left per style,
   per theme, and in nights.
4. Every graph Short (nightly or requested) also arrives in the chat as a
   video, right after its ✅ message, so you can watch it on the phone before
   publishing. Quiz Shorts don't (there can be many a night): `/preview` lists
   the 10 newest Shorts as buttons and sends the one you tap. Free, no YouTube
   quota; Telegram's 50 MB bot limit is far above a Short (~7–12 MB).
5. `/grow [question]` runs the growth review now (see below).

Only one video is made at a time. A request waits for a running video; the
02:00 daily video waits (up to 4 h) for a running request instead of
skipping the day. Keep YouTube's quota in mind: about 3 videos a day in total.
The bot only obeys `TELEGRAM_CHAT_ID`; messages from anyone else are ignored.
Bot logs: `journalctl --user -u barrace-bot`; each request's output:
`videos/.requests/`.

## Running steps by hand

```bash
cd ~/barrace
A="uv run --project automation automation/daily.py"
$A pick                      # prints {"dir": "videos/…"}; takes the lock
$A research videos/<dir>     # Claude writes data, video.toml, metadata.json …
$A render   videos/<dir>     # out/main.mp4, out/short.mp4, out/thumb.png
$A upload   videos/<dir>     # private upload, resumes if interrupted
$A finish   videos/<dir> --status uploaded   # or failed; releases the lock
```

A step that fails writes `videos/<dir>/error.txt`. Claude's full output is in
`videos/<dir>/research.log`; n8n keeps each run's output under Executions.

## Common problems

| message | fix |
|---|---|
| `YouTube login expired or missing` | `ssh -L 8080:localhost:8080 <machine>`, then `$A auth`, open the URL in your browser |
| `claude exited 1` + "Invalid API key"/"login" | `claude setup-token` again; update `CLAUDE_CODE_OAUTH_TOKEN` in `~/.config/barrace/env`; `systemctl --user restart n8n` |
| `usage limit` | the run already waited 30 min and retried once; it'll work on the next run, or run it by hand later |
| `quotaExceeded` | YouTube API allows ~3 runs a day (10,000 units; one run ≈ 3,250). Wait until midnight Pacific |
| `barrace validate failed` | look at `research.log`; re-run with a clearer comment |
| `research gave up, no video made` | Claude found no trustworthy source and would not invent numbers (reasons in `research_notes.md`). The slot already tried up to two more topics. Reword the topic to something with a published table, or drop it |
| no Telegram message | check `TELEGRAM_BOT_TOKEN` / `TELEGRAM_CHAT_ID` in `~/.config/barrace/env` |
| Telegram "❌ barrace: n8n run … failed" | n8n itself saw the run fail (from the "barrace error alert" workflow). If a pipeline report came just before, it is the same failure; otherwise the script could not start: open n8n → Executions for the output |
| no message at all by ~03:30 | the machine was off/asleep or n8n was down: `systemctl --user status n8n` |
| bot doesn't answer | `systemctl --user status barrace-bot`; `journalctl --user -u barrace-bot -n 30` |
| a run seems stuck / "locked" | a run holds `videos/.lock` (stale after 6 h). Delete it only if no run is active |

## Limits to know

- **YouTube audit:** until Google approves the API project's audit, every
  uploaded video is locked private and *can't* be made public, even by hand.
  Apply at setup time (link in the setup skill).
- **Thumbnails** need a phone-verified channel.
- Research uses your Claude subscription (Sonnet, usually 5–10 min, hard limit 20 min) and
  shares its usage limits with your own Claude use.

## How topics are picked (since 2026-12-03)

File order in `topics.csv` is the plan: each night takes the first row of each
slot's style (`BARRACE_SLOTS`, e.g. `race,pillars,stocks`; `lines` = stocks or
compare). Weekday themes no longer pick topics; `theme` only names the playlist.
`pin:` rows still go first.

- **Weekly, in the growth review:** `automation/rank.py` scores every waiting
  graph topic from the 2-day view checks (`videos/growth/views.csv`: words and
  styles of Shorts that beat the usual views score up) and sorts the file, best
  first, with variety (no run of look-alike topics). The first 10 graph rows,
  pinned rows and quiz rows keep their place. Nothing is ranked before 10
  checked graph Shorts exist.
- **Daily, in the 2-day view check:** a graph Short with 2× the usual views
  moves up to 3 waiting topics that share its title words to the top
  (Telegram: "🔁 … Moved up next: …").

## Shorts format (since 2026-12-03)

38 seconds (`short_seconds`), no intro card: the chart moves from frame 1 under
the `hook` question from `video.toml`; 8 bars; "NEW #1" flash and chime on a
lead change; the result holds for the last 3 seconds with a follow line, so
the Short loops. Sound effects are synthesised (`src/sound.rs`) over the music
and the mix is normalised to -14 LUFS.

## Fully automatic mode (since 2026-12-03)

Two lines in `~/.config/barrace/env` (then `systemctl --user restart n8n barrace-bot`):

- `BARRACE_SCOUT=daily`: every nightly run starts with the trend scout. Up to 3
  timely topics (graphs or a researched quiz) go straight to the top of
  `topics.csv`, with a Telegram note, no approval. The weekly scout with
  Add/Skip buttons still works.
- `BARRACE_PUBLISH=on`: each upload gets a go-live time (see the top of this file).

**To stop it:** remove either line and restart the two services. To stop one
video, set it to Private in YouTube Studio before its go-live time. To stop
everything tonight: `systemctl --user stop n8n`.

## Quiz kinds

- **Flags, capitals** (`Guess the Flag: Europe #3`) and **Which Is Bigger**
  (`Which Is Bigger: Population #1`, `Area`, `Economy`; World Bank figures in
  `automation/quiz_data/country_stats.csv`): generated from bundled data, no
  Claude. When `topics.csv` has no quiz row the next title is generated:
  about one "Which Is Bigger" for every two flag/capital quizzes.
- **Researched quizzes**: any other `quiz` title (`Guess the Footballer:
  Champions League #1`, `Food Quiz: Where Is It From? #1`) goes through the
  research step, which writes `quiz.csv` with a source per question. The
  scout proposes these; you can add rows by hand too.

## Pause from Telegram, weekly comparison

- `/pause` (bot): videos are still made, but new uploads stay private and the
  daily scout adds nothing; the reply lists uploads that are already scheduled
  (only you can set those to Private in Studio). `/resume` undoes it. The flag
  is `videos/.paused`. `/status` shows the mode.
- Every Monday the nightly run sends "📈 Before vs after the new Shorts":
  views per Short at the 2-day check and % watched, before and after
  2026-12-04 (`views.CHANGE`). Read-only.

## Flag battle (one a night with the `battle` slot)

`style = "battle"` renders a physics game: the balls of `battle.csv`
(`name,image,color`, 2–8 rows) bounce in a round arena, each tied to the wall by
links. A ball's body cuts the others' links, a wall bounce adds new ones, a ball
with no link left is out, the last one wins. The sounds (bounce notes climbing a
pentatonic scale, a snip per cut, a boom per knock-out) are made from the fight
itself and mixed over a track from `music/battle/` (or `music/`).

`[battle]` in `video.toml` sets it up (defaults in brackets): `seed` (1),
`speed` (520 px/s), `ball_radius` (34), `starting_links` (5), `links_per_bounce`
(3), `links_per_opponent` (0), `link_spread` (0.1 rad: a bounce's links sit close together), `warmup_seconds` (3: the
3·2·1 opening, nothing is cut), `cut_shield_seconds` (0.3: after losing a link a
ball is safe this long; shrinks to 0 by sudden death), `sudden_death_seconds`
(30: no new links, balls speed up), `max_seconds` (52: most links wins).
`barrace validate` runs the fight without drawing and prints
`winner: <name> after <n> s`.

Nightly: add `battle` to `BARRACE_SLOTS` (e.g. `race,pillars,stocks,battle`).
`automation/battle.py` then makes one a night without research: titles rotate
`Flag Battle: Europe / World / Americas / Asia Pacific / Africa #N`, the six
flags come from a fixed list (countries with a war in progress are left out,
rule 7), and the first seed whose fight lasts 30–46 s is used. Title and
description never say who wins; the description says it is a random game that
says nothing about the real countries. A `battle` row in `topics.csv`
(`battle,Flag Battle: Europe #7`) is made first if you add one by hand.

## Top-10 countdown (built, switched off)

`style = "countdown"` in `video.toml` renders `pillars.csv` as a 38-second
countdown: the 10 largest values from #10 to #1, each with picture, name and
value, the earlier ranks stacking up below, a beat of suspense before #1.
Shorts only. Try one by hand: copy a pillars video folder, change `style`, then
`target/release/barrace render <dir> --format short`.

To let the nightly run use it: `BARRACE_COUNTDOWN=on` in `~/.config/barrace/env`
(then restart n8n and the bot). Research then turns ranking-type `pillars`
topics into countdowns and keeps the pillar walk for records over time. Stats
and the weekly comparison count them as style `countdown`.

## More bot commands

`/plan` (the daily line-up: every video format with how many a night, then the
next run's titles in order), `/schedule` (what goes public next, with Studio links), `/skip <words>` (remove
a waiting topic; logged in `videos/growth/dropped.csv`), `/report` (the Monday
before/after comparison, any day).

## Look and sound, second pass (2026-12-04)

- Race: gradient backdrop with soft glows (dark theme without a custom
  `background`), a light shine on the bars.
- Pillars: about two pillars across in a Short (bigger text), the pillar in
  focus centred, a gold "#1" badge on the largest value.
- Stocks: only real logos are shown at the line heads; photos become initials
  in the line colour. Bigger line labels.
- "Which Is Bigger": each choice shows its country's flag (`quiz.csv` columns
  `ia`–`id`, optional small picture per choice, usable by researched quizzes too).
- Sound: chimes, pops and whooshes rotate through three variants.
