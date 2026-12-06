"""Flag battle Shorts: generator, safe wording, pipeline routing, the nightly slot."""
import csv
import json
import shutil
import subprocess
from datetime import date
from pathlib import Path
from types import SimpleNamespace

import pytest

import battle
import daily
import scout

ROOT = Path(__file__).resolve().parents[2]


def fake_fetch(iso2, dest, cache):
    dest.write_bytes(b"\x89PNG fake " + iso2.encode())


def fake_validate(seconds):
    """A `barrace validate` that reports each seed's fight as the next of `seconds`."""
    left = list(seconds)

    def run(cmd, **kw):
        secs = left.pop(0) if len(left) > 1 else left[0]
        return SimpleNamespace(returncode=0, stdout=f"balls: 6\nwinner: Spain after {secs} s\n", stderr="")
    return run


def test_titles_rotate_sets_and_count_up():
    used = []
    for _ in range(15):
        t = battle.next_title(used)
        assert t not in used and battle.is_battle(t)
        battle.pick(t)
        used.append(t)
    assert used[:3] == ["Flag Battle: Europe #1", "Flag Battle: World #1", "Flag Battle: Americas #1"]
    assert used[3] == "Flag Battle: Europe #2"
    with pytest.raises(battle.BattleError, match="unknown battle set"):
        battle.parse_title("Flag Battle: Atlantis #1")
    with pytest.raises(battle.BattleError, match="looks like"):
        battle.parse_title("Guess the Flag: Europe #1")


def test_six_different_balls_and_the_same_six_every_time():
    a = battle.pick("Flag Battle: Europe #4")
    assert a == battle.pick("flag battle: europe #4") and len({iso for iso, _ in a}) == 6
    assert all(iso in battle.POOLS["europe"] for iso, _ in a)
    assert a != battle.pick("Flag Battle: Europe #5")


def test_generate_takes_the_first_seed_with_a_good_length(tmp_path):
    d = tmp_path / "v"
    d.mkdir()
    battle.generate(tmp_path, d, "Flag Battle: Europe #1", "barrace", fetch=fake_fetch, run=fake_validate([12, 55, 38, 20]))
    rows = list(csv.DictReader((d / "battle.csv").open()))
    assert len(rows) == 6 and all((d / r["image"]).exists() for r in rows)
    assert len({r["color"] for r in rows}) == 6
    toml = (d / "video.toml").read_text()
    assert 'style = "battle"' in toml and "reviewed = true" in toml and "[battle]\nseed = " in toml
    first = int(toml.rsplit("seed = ", 1)[1])
    battle.generate(tmp_path, d, "Flag Battle: Europe #1", "barrace", fetch=fake_fetch, run=fake_validate([38]))
    assert int((d / "video.toml").read_text().rsplit("seed = ", 1)[1]) == first - 2  # third seed tried above
    assert "Spain wins after 38 s" in (d / "research_notes.md").read_text()


def test_title_and_description_are_safe_and_do_not_say_who_wins(tmp_path):
    d = tmp_path / "v"
    d.mkdir()
    battle.generate(tmp_path, d, "Flag Battle: World #2", "barrace", fetch=fake_fetch, run=fake_validate([40]))
    meta = json.loads((d / "metadata.json").read_text())
    assert set(meta) == {"short"}
    s = meta["short"]
    assert len(s["title"]) <= 100 and "Who Wins?" in s["title"] and "Flag Battle Simulation World #2" in s["title"]
    assert "SIMULATION, NOT REAL" in s["description"] and "nothing about the real countries" in s["description"]
    assert "public domain" in s["description"]
    assert "wins after" not in s["description"] and "Spain wins" not in s["title"]
    assert not scout.unsafe(s["title"]) and not scout.unsafe(s["description"])


def test_no_country_at_war_is_in_the_pools():
    left_out = {"ru", "ua", "il", "ps", "sd", "mm", "sy", "ye", "ir", "kp", "af", "cd", "so", "ly", "lb"}
    assert not left_out & set(battle.POOLS["world"])


def battle_dir(tmp_path, title="Flag Battle: Europe #1"):
    d = tmp_path / "videos" / "b"
    d.mkdir(parents=True)
    (d / "topic.json").write_text(json.dumps({"row": {"style": "battle", "title": title}}))
    return d


def test_research_step_generates_without_claude(tmp_path, monkeypatch):
    d = battle_dir(tmp_path)
    monkeypatch.setattr(battle.generate, "__defaults__", (fake_fetch, subprocess.run))
    calls = []

    def run(cmd, **kw):
        calls.append(cmd[1])
        return SimpleNamespace(returncode=0, stdout="winner: Italy after 36 s\n", stderr="")
    daily.research(tmp_path, d, run=run, sleep=lambda s: None)
    assert calls == ["validate"] and (d / "battle.csv").exists()
    assert daily.formats(d) == ("short",)


def test_research_step_reports_a_bad_title(tmp_path):
    d = battle_dir(tmp_path, "Flag Battle: Atlantis #1")
    with pytest.raises(daily.StepError, match="unknown battle set"):
        daily.research(tmp_path, d, run=None, sleep=None)
    assert "unknown battle set" in daily.row_problem({"style": "battle", "title": "Flag Battle: Atlantis #1"})
    assert daily.row_problem({"style": "battle", "title": "Flag Battle: Africa #3"}) is None


def test_the_battle_slot_makes_one_a_night_and_adds_its_own_row(tmp_path, monkeypatch):
    monkeypatch.delenv("BARRACE_MAIN", raising=False)
    monkeypatch.setenv("BARRACE_QUIZ", "off")
    monkeypatch.setenv("BARRACE_SLOTS", "race,battle")
    monkeypatch.setenv("BARRACE_QUOTA", "10000")
    daily.write_rows(tmp_path / "topics.csv", daily.TOPIC_COLS, [{"style": "race", "title": "R"}, {"style": "race", "title": "R2"}])

    def up(root, d):
        daily.Quota(root).spend(daily.COST_VIDEO)
        (d / "upload.json").write_text(json.dumps({"short": "s"}))
    steps = [("research", lambda r, d: None), ("render", lambda r, d: None), ("upload", up)]
    for day, want in [(4, "Flag Battle: Europe #1"), (5, "Flag Battle: World #1")]:
        plan = daily.plan_night(daily.read_rows(tmp_path / "topics.csv"), [], date(2026, 12, day), 10000,
                                daily.read_rows(tmp_path / "topics_done.csv") if (tmp_path / "topics_done.csv").exists() else [])
        assert [(s, r["title"]) for s, r in plan][1] == ("battle", want)
        assert daily.run_all(tmp_path, date(2026, 12, day), steps=steps, notify=lambda m: None) == 0
        done = [r["title"] for r in daily.read_rows(tmp_path / "topics_done.csv")]
        assert done[-1] == want and sum(battle.is_battle(t) for t in done) == day - 3


def test_generated_folder_renders_with_barrace(tmp_path):
    bb = ROOT / "target" / "release" / "barrace"
    if not bb.exists() or not shutil.which("ffmpeg"):
        pytest.skip("barrace or ffmpeg missing")
    d = tmp_path / "v"
    d.mkdir()

    def blank_flag(iso2, dest, cache):  # a real PNG: the renderer opens it
        shutil.copyfile(ROOT / "automation" / "tests" / "data" / "flag.png", dest)
    battle.generate(ROOT, d, "Flag Battle: Europe #1", str(bb), fetch=blank_flag)
    v = subprocess.run([str(bb), "validate", str(d)], cwd=ROOT, capture_output=True, text=True)
    assert v.returncode == 0 and "balls: 6" in v.stdout, v.stdout + v.stderr
    secs = int(v.stdout.split(" after ")[1].split(" s")[0])
    assert battle.GOOD_SECONDS[0] <= secs <= battle.GOOD_SECONDS[1]
