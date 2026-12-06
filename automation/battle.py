"""Tether battle Shorts: a physics game between six flags, one a night.

Nothing is researched: the balls are picked from a fixed list of countries and the
fight itself is the renderer's simulation (`style = "battle"`, see src/battle/).
It is a game with a random outcome and says nothing about the real countries;
the description says so (CLAUDE.md rule 7).

Flags: flagcdn.com (public domain).
"""
import json
import random
import re
import subprocess
from pathlib import Path

import quiz

TITLE = re.compile(r"^flag\s+battle\s*:\s*(.+?)\s*#\s*(\d+)\s*$", re.I)
BALLS = 6
# iso2 -> short name. Countries with a war or armed conflict in progress are left
# out on purpose (rule 7); check this list when the news changes.
POOLS = {
    "europe": {"de": "Germany", "fr": "France", "it": "Italy", "es": "Spain", "gb": "UK",
               "pl": "Poland", "nl": "Netherlands", "be": "Belgium", "se": "Sweden",
               "no": "Norway", "dk": "Denmark", "fi": "Finland", "ie": "Ireland",
               "pt": "Portugal", "gr": "Greece", "at": "Austria", "ch": "Switzerland",
               "cz": "Czechia", "hu": "Hungary", "ro": "Romania", "hr": "Croatia"},
    "americas": {"us": "USA", "ca": "Canada", "mx": "Mexico", "br": "Brazil", "ar": "Argentina",
                 "cl": "Chile", "co": "Colombia", "pe": "Peru", "uy": "Uruguay", "cr": "Costa Rica"},
    "asia pacific": {"jp": "Japan", "kr": "South Korea", "in": "India", "id": "Indonesia",
                     "vn": "Vietnam", "th": "Thailand", "ph": "Philippines", "my": "Malaysia",
                     "sg": "Singapore", "au": "Australia", "nz": "New Zealand"},
    "africa": {"za": "South Africa", "eg": "Egypt", "ng": "Nigeria", "ma": "Morocco", "ke": "Kenya",
               "gh": "Ghana", "sn": "Senegal", "tz": "Tanzania", "tn": "Tunisia", "dz": "Algeria"},
}
POOLS["world"] = {k: v for p in list(POOLS.values()) for k, v in p.items()}
ROTATION = ["europe", "world", "americas", "europe", "asia pacific", "world", "africa"]
NAMES = {"europe": "Europe", "world": "World", "americas": "Americas",
         "asia pacific": "Asia Pacific", "africa": "Africa"}
# link colours: bright and far apart, so six balls' links can be told apart
COLORS = ["#facc15", "#3b82f6", "#22c55e", "#f97316", "#e11d48", "#f472b6", "#22d3ee", "#a78bfa"]
GOOD_SECONDS = (30, 46)  # a fight this long keeps people watching and stays a Short
SEEDS = 40


class BattleError(Exception):
    pass


def is_battle(title: str) -> bool:
    return bool(TITLE.match(title or ""))


def parse_title(title: str) -> tuple[str, int]:
    m = TITLE.match(title or "")
    if not m:
        raise BattleError('a battle title looks like "Flag Battle: Europe #1"')
    cat = m.group(1).lower()
    if cat not in POOLS:
        raise BattleError(f"unknown battle set {m.group(1)!r}; one of: {', '.join(sorted(NAMES.values()))}")
    return cat, int(m.group(2))


def next_title(used: list[str]) -> str:
    """Next battle: sets rotate, numbers count up per set. `used` = earlier battle titles."""
    n = sum(1 for t in used if is_battle(t))
    cat = ROTATION[n % len(ROTATION)]
    number = 1 + sum(1 for t in used if is_battle(t) and parse_title_safe(t) == cat)
    return f"Flag Battle: {NAMES[cat]} #{number}"


def parse_title_safe(title: str) -> str | None:
    try:
        return parse_title(title)[0]
    except BattleError:
        return None


def pick(title: str) -> list[tuple[str, str]]:
    """The six (iso2, name) of a battle: the same title always gives the same six."""
    cat, _ = parse_title(title)
    pool = sorted(POOLS[cat].items())
    return random.Random(title.lower()).sample(pool, BALLS)


def _write(d: Path, title: str, balls: list[tuple[str, str]], seed: int) -> None:
    lines = ["name,image,color"] + [f"{name},flags/{iso2}.png,{COLORS[i]}" for i, (iso2, name) in enumerate(balls)]
    (d / "battle.csv").write_text("\n".join(lines) + "\n", encoding="utf-8")
    (d / "video.toml").write_text(
        f"style = \"battle\"\ntitle = {quiz._toml_str(title)}\n"
        "hook = \"Who will win?\"\nsubtitle = \"Lose every link and you're out\"\n"
        "reviewed = true  # a generated game: nothing to check\n\n"
        f"[battle]\nseed = {seed}\n", encoding="utf-8")


def _fight(root: Path, d: Path, bin_path: str, run) -> tuple[str, int]:
    """(winner, seconds) of the folder's fight, from `barrace validate`."""
    v = run([bin_path, "validate", str(d)], cwd=root, capture_output=True, text=True)
    m = re.search(r"^winner: (.+) after (\d+) s$", v.stdout or "", re.M)
    if v.returncode != 0 or not m:
        raise BattleError(f"barrace validate failed\n{(v.stdout or '') + (v.stderr or '')}"[-800:])
    return m.group(1), int(m.group(2))


def generate(root: Path, d: Path, title: str, bin_path: str, fetch=quiz.fetch_flag, run=subprocess.run) -> None:
    """Write every input file of a battle video into `d`."""
    cat, number = parse_title(title)
    balls = pick(title)
    flags = d / "flags"
    flags.mkdir(parents=True, exist_ok=True)
    for iso2, _ in balls:
        try:
            fetch(iso2, flags / f"{iso2}.png", root / "videos" / "flagcache")
        except (quiz.QuizError, OSError) as e:
            raise BattleError(f"flag {iso2}: {e}") from e
    # the first seed whose fight has a good length (the same title always tries the
    # same seeds, so a re-run makes the same video)
    first = random.Random("seed " + title.lower()).randrange(1, 1_000_000)
    best = None
    for seed in range(first, first + SEEDS):
        _write(d, title, balls, seed)
        winner, secs = _fight(root, d, bin_path, run)
        if GOOD_SECONDS[0] <= secs <= GOOD_SECONDS[1]:
            best = (seed, winner, secs)
            break
        if best is None or abs(secs - 38) < abs(best[2] - 38):
            best = (seed, winner, secs)
    seed, winner, secs = best
    _write(d, title, balls, seed)
    names = [name for _, name in balls]
    listed = ", ".join(names[:-1]) + " and " + names[-1]
    desc = (f"{listed}: six flags in one arena. Every ball is tied to the wall by links. "
            "Touch another ball's link and it is cut; a wall bounce adds three new ones. "
            "Lose every link and you're out. Who did you pick? Comment before the end!\n\n"
            "SIMULATION, NOT REAL: a physics game with a random result, just for fun. It says "
            "nothing about the real countries.\n\nFlags: flagcdn.com (public domain).")
    yt_title = f"{names[0]} vs {names[1]} vs {names[2]}… Who Wins? | Flag Battle Simulation {NAMES[cat]} #{number}"
    tags = ["flag battle", "countryballs", "marble race", "simulation", "satisfying", "physics",
            "flags", "who will win", NAMES[cat], *names]
    (d / "metadata.json").write_text(json.dumps({"short": {
        "title": yt_title[:100], "description": desc, "tags": tags}}, indent=2, ensure_ascii=False))
    (d / "research_notes.md").write_text(
        f"# {title}\n\nGenerated by automation/battle.py: no data, a physics game.\n\n"
        f"Balls: {listed}.\nSeed {seed}: {winner} wins after {secs} s (the title and "
        "description do not say who).\nFlags: flagcdn.com (public domain).\n", encoding="utf-8")
