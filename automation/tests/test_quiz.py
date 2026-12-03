"""Flag / capital quiz Shorts: generator, pipeline routing, Short-only upload, quota gate."""
import collections
import csv
import json
import os
import subprocess
from pathlib import Path
from types import SimpleNamespace

import pytest

import daily
import quiz
import youtube

ROOT = Path(__file__).resolve().parents[2]


def test_parse_title():
    assert quiz.parse_title("Guess the Flag: Europe #3") == ("flag", "europe", 3)
    assert quiz.parse_title("guess the  capital :  Indian   States  # 12") == ("capital", "indian states", 12)
    for bad in ("Guess the Flag: Mars #1", "Guess the Flag: Europe", "Flags of Europe #2",
                "Guess the Capital: Look-Alikes #1", "Guess the Flag: Europe #0"):
        with pytest.raises(quiz.QuizError):
            quiz.parse_title(bad)


def test_every_planned_quiz_title_builds():
    rows = daily.read_rows(ROOT / "topics.plan.csv")
    titles = [r["title"] for r in rows if r["style"] == "quiz"]
    assert len(titles) >= 365
    for t in titles:
        _, _, qs = quiz.build(t)
        assert len(qs) == quiz.QUESTIONS
        assert len({q["key"] for q in qs}) == quiz.QUESTIONS, t
        for q in qs:
            assert len(set(q["choices"])) == 4 and q["choices"][q["correct"] - 1] == q["answer"]


def test_build_is_deterministic_and_rotates_through_the_set():
    assert quiz.build("Guess the Flag: Asia #4") == quiz.build("Guess the Flag: Asia #4")
    seen = collections.Counter()
    n_pool = len(quiz.pool("flag", "europe"))
    for n in range(1, n_pool // quiz.QUESTIONS + 1):  # no repeats until the set is used up
        for q in quiz.build(f"Guess the Flag: Europe #{n}")[2]:
            seen[q["key"]] += 1
    assert max(seen.values()) == 1


def test_sets_hold_what_their_names_say():
    regions = {q["region"] for q in quiz.pool("flag", "africa")}
    assert regions == {"africa"}
    assert all(q["group"] for q in quiz.pool("flag", "look-alikes"))
    caps = {q["answer"] for q in quiz.pool("capital", "world")}
    assert "Paris" in caps and not any("/" in c for c in caps)  # multi-capital countries left out
    states = quiz.pool("capital", "indian states")
    assert len(states) == 28 and not any(q["image"] for q in states)


def test_lookalike_questions_use_lookalike_wrong_answers():
    _, _, qs = quiz.build("Guess the Flag: Look-Alikes #1")
    pool = {q["answer"]: q["group"] for q in quiz.pool("flag", "look-alikes")}
    for q in qs:
        same = [c for c in q["choices"] if c != q["answer"] and pool.get(c) == q["group"]]
        group_size = sum(1 for g in pool.values() if g == q["group"])
        assert len(same) == min(3, group_size - 1), q


def fake_fetch(iso2, dest, cache):
    dest.write_bytes(b"\x89PNG fake " + iso2.encode())


def test_generate_writes_a_complete_short_folder(tmp_path):
    d = tmp_path / "v"
    d.mkdir()
    quiz.generate(tmp_path, d, "Guess the Flag: Europe #3", fetch=fake_fetch)
    rows = list(csv.DictReader((d / "quiz.csv").open()))
    assert len(rows) == 10 and all((d / r["image"]).exists() for r in rows)
    assert all(r["fact"].startswith("Capital") for r in rows)
    toml = (d / "video.toml").read_text()
    assert 'style = "quiz"' in toml and 'title = "Guess the Flag"' in toml and "reviewed = true" in toml
    meta = json.loads((d / "metadata.json").read_text())
    assert set(meta) == {"short"}  # Short only
    assert "public domain" in meta["short"]["description"] and "CC0" in meta["short"]["description"]
    assert "Wikidata" in (d / "research_notes.md").read_text()


def test_generated_folder_passes_barrace_validate(tmp_path):
    bb = ROOT / "target" / "release" / "barrace"
    if not bb.exists():
        pytest.skip("barrace not built")
    d = tmp_path / "v"
    d.mkdir()
    quiz.generate(tmp_path, d, "Guess the Capital: Indian States #2", fetch=fake_fetch)
    r = subprocess.run([str(bb), "validate", str(d)], capture_output=True, text=True)
    assert r.returncode == 0, r.stdout + r.stderr
    assert "questions: 10" in r.stdout


def quiz_dir(tmp_path, title="Guess the Flag: Europe #1"):
    d = tmp_path / "videos" / "q"
    d.mkdir(parents=True)
    (d / "topic.json").write_text(json.dumps({"row": {"style": "quiz", "title": title}}))
    return d


def test_research_step_generates_without_claude(tmp_path, monkeypatch):
    d = quiz_dir(tmp_path)
    monkeypatch.setattr(quiz, "fetch_flag", fake_fetch)
    calls = []

    def run(cmd, **kw):
        calls.append(cmd)
        return SimpleNamespace(returncode=0, stdout="ok", stderr="")
    daily.research(tmp_path, d, run=run, sleep=lambda s: None)
    assert [c[1] for c in calls] == ["validate"]  # no claude
    assert (d / "quiz.csv").exists()


def test_research_step_reports_a_bad_quiz_title(tmp_path):
    d = quiz_dir(tmp_path, "Guess the Flag: Atlantis #1")
    with pytest.raises(daily.StepError, match="unknown flag quiz"):
        daily.research(tmp_path, d, run=None, sleep=None)


def test_render_step_makes_the_short_only(tmp_path):
    d = quiz_dir(tmp_path)
    calls = []

    def run(cmd, **kw):
        calls.append(cmd)
        return SimpleNamespace(returncode=0, stdout="", stderr="")
    daily.render(tmp_path, d, run=run)
    assert [c[1:] for c in calls] == [["render", str(d), "--format", "short"]]


class FakeYT:
    def __init__(self):
        self.inserted, self.thumbs = [], []

    def insert(self, path, body):
        self.inserted.append(path.name)
        return "id-" + path.stem

    def set_thumbnail(self, vid, path):
        self.thumbs.append(vid)


def test_upload_short_only_no_thumbnail(tmp_path):
    (tmp_path / "out").mkdir()
    (tmp_path / "out" / "short.mp4").write_text("x")
    (tmp_path / "metadata.json").write_text(json.dumps({"short": {"title": "Guess the Flag: Asia #1"}}))
    yt = FakeYT()
    q = daily.Quota(tmp_path, limit=10000, day="2026-11-23")
    state = youtube.upload_all(tmp_path, yt, q)
    assert yt.inserted == ["short.mp4"] and yt.thumbs == []
    assert state == {"short": "id-short"} and q.used == daily.COST_VIDEO


def test_quiz_report_names_the_short_only():
    msg = daily.report({"style": "quiz", "title": "Guess the Flag: Asia #1", "youtube_url": ""},
                       {"short": "abc"}, "uploaded", "", "")["message"]
    assert "Short: https://studio.youtube.com/video/abc/edit" in msg and "Main" not in msg


def test_next_title_rotates_sets_and_continues_numbers():
    assert quiz.next_title([]) == "Guess the Flag: Europe #1"
    assert quiz.next_title(["Guess the Flag: Europe #7"]) == "Which Is Bigger: Population #1"
    assert quiz.next_title(["Guess the Flag: Europe #7", "Which Is Bigger: Population #1"]) == \
        "Guess the Capital: World #1"
    plan = [r["title"] for r in daily.read_rows(ROOT / "topics.plan.csv") if r["style"] == "quiz"]
    used = list(plan)
    for _ in range(60):
        t = quiz.next_title(used)
        assert t not in used
        quiz.build(t)  # every generated title is a valid quiz
        used.append(t)
    new = collections.Counter(quiz.parse_title(t)[:2] for t in used[len(plan):])
    assert min(n for k, _, n in map(quiz.parse_title, used[len(plan):]) if k != "bigger") > 26  # continues the plan
    flags = collections.Counter({k: v for k, v in new.items() if k[0] == "flag"})
    assert flags.most_common(1)[0][0] == ("flag", "world mix")  # biggest pool, most often


def _night(tmp_path, monkeypatch, quota, quiz_env=None):
    monkeypatch.delenv("BARRACE_MAIN", raising=False)
    if quiz_env:
        monkeypatch.setenv("BARRACE_QUIZ", quiz_env)
    else:
        monkeypatch.delenv("BARRACE_QUIZ", raising=False)
    monkeypatch.setenv("BARRACE_QUOTA", str(quota))
    daily.write_rows(tmp_path / "topics.csv", daily.TOPIC_COLS,
                     [{"style": "race", "title": "R", "theme": "sports"}])

    def up(root, d):  # a Short-only upload, as youtube.upload_all now does
        daily.Quota(root).spend(daily.COST_VIDEO)
        (d / "upload.json").write_text(json.dumps({"short": "s"}))
    steps = [("research", lambda r, d: None), ("render", lambda r, d: None), ("upload", up)]
    sent = []
    from datetime import date
    assert daily.run_all(tmp_path, date(2026, 11, 23), steps=steps, notify=sent.append) == 0
    return [r["title"] for r in daily.read_rows(tmp_path / "topics_done.csv")], sent


def test_quiz_shorts_fill_the_quota_left_after_graph_shorts(tmp_path, monkeypatch):
    done, sent = _night(tmp_path, monkeypatch, 10000)
    assert done[0] == "R" and len(done) == 6  # 1 graph Short + 5 quizzes = 9,600 units
    assert all(t.startswith(("Guess the", "Which Is Bigger")) for t in done[1:]) and len(set(done)) == 6
    assert not any("no quiz" in m for m in sent)
    (tmp_path / "big").mkdir()
    done, _ = _night(tmp_path / "big", monkeypatch, 40000)
    assert len(done) == 25  # 40,000 // 1,600


def test_quiz_off_makes_graph_shorts_only(tmp_path, monkeypatch):
    done, _ = _night(tmp_path, monkeypatch, 10000, quiz_env="off")
    assert done == ["R"]


def test_graph_videos_are_short_only_by_default(tmp_path, monkeypatch):
    monkeypatch.delenv("BARRACE_MAIN")
    d = tmp_path / "videos" / "g"
    d.mkdir(parents=True)
    (d / "topic.json").write_text(json.dumps({"row": {"style": "race", "title": "R"}}))
    calls = []
    daily.render(tmp_path, d, run=lambda cmd, **kw: calls.append(cmd) or
                 SimpleNamespace(returncode=0, stdout="", stderr=""))
    assert [c[1:] for c in calls] == [["render", str(d), "--format", "short"]]
    (d / "out").mkdir()
    (d / "out" / "short.mp4").write_text("x")
    (d / "metadata.json").write_text(json.dumps({"main": {"title": "M"}, "short": {"title": "S"}}))
    yt = FakeYT()
    state = youtube.upload_all(d, yt, daily.Quota(tmp_path, limit=10000, day="2026-11-23"))
    assert yt.inserted == ["short.mp4"] and yt.thumbs == [] and state == {"short": "id-short"}
    msg = daily.report({"style": "race", "title": "R", "youtube_url": "", "theme": "sports"},
                       state, "uploaded", "", "")["message"]
    assert "Short:" in msg and "Main" not in msg and "Playlist: Sports" in msg


def test_graph_shorts_are_sent_to_telegram_but_quiz_shorts_are_not(tmp_path):
    sent = []
    for name, quiz in (("graph", False), ("quiz", True)):
        d = tmp_path / name
        (d / "out").mkdir(parents=True)
        (d / "out" / "short.mp4").write_bytes(b"mp4")
        (d / "topic.json").write_text(json.dumps(
            {"row": {"title": f"T {name}", "style": "quiz" if quiz else "race"}}))
        code = daily.run_steps(tmp_path, d, [], [].append,
                               lambda status: {"message": status},
                               send_video=lambda p, c: sent.append((p, c)))
        assert code == 0
    assert sent == [(tmp_path / "graph" / "out" / "short.mp4", "🎬 T graph (Short preview)")]


def test_telegram_upload_body_carries_fields_and_the_file(tmp_path):
    f = tmp_path / "short.mp4"
    f.write_bytes(b"\x00VIDEO\x01")
    body, ctype = daily.multipart({"chat_id": 5, "caption": "hi"}, "video", f)
    boundary = ctype.split("boundary=")[1]
    assert ctype.startswith("multipart/form-data")
    assert b'name="chat_id"\r\n\r\n5\r\n' in body
    assert b'name="video"; filename="short.mp4"' in body and b"\x00VIDEO\x01" in body
    assert body.endswith(f"--{boundary}--\r\n".encode())


def test_default_nightly_slots_skip_lines_so_quizzes_get_its_quota(monkeypatch):
    monkeypatch.delenv("BARRACE_SLOTS")
    monkeypatch.delenv("BARRACE_MAIN")
    monkeypatch.setenv("BARRACE_QUIZ", "on")
    topics = [{"style": s, "title": t, "theme": ""} for s, t in
              (("race", "R"), ("pillars", "P"), ("compare", "A vs B"), ("quiz", "Guess the Flag: Asia #1"))]
    from datetime import date
    plan = daily.plan_night(topics, [], date(2026, 11, 27), 10000)
    assert [slot for slot, _ in plan] == ["race", "pillars", "quiz", "quiz", "quiz", "quiz"]
    monkeypatch.setenv("BARRACE_SLOTS", "race, lines, bogus")
    assert daily.graph_slots() == ["race", "lines"]


def test_generated_quizzes_mix_flags_with_few_capitals_and_skip_weak_sets():
    used = []
    for _ in range(40):
        used.append(quiz.next_title(used))
    parsed = [quiz.parse_title(t) for t in used]
    caps = [p for p in parsed if p[0] == "capital"]
    bigger = [p for p in parsed if p[0] == "bigger"]
    assert 12 <= len(bigger) <= 14  # one in three is a "Which Is Bigger" data quiz
    assert 6 <= len(caps) <= 8  # about 1 in 4 of the rest
    assert not {("capital", "africa"), ("capital", "indian states")} & {p[:2] for p in parsed}
    for a, b in zip(parsed, parsed[1:]):
        assert a[:2] != b[:2]  # never the same set twice in a row
    assert quiz.parse_title("Guess the Capital: Indian States #9")  # still valid on request


def test_quiz_titles_are_translated_for_every_generated_set():
    for kind, cat in quiz.SET_NAMES:
        if kind == "bigger":
            continue
        loc = quiz.local_titles(f"Guess the {kind.title()}: {quiz.SET_NAMES[(kind, cat)]} #3")
        assert set(loc) == set(quiz.LOCAL_TITLE) and all("#3" in v["title"] for v in loc.values())
    assert quiz.local_titles("Guess the Flag: Europe #2")["de"]["title"] == \
        "Errate die Flagge: Europa #2 | Schaffst du 10/10?"


def test_which_is_bigger_answer_is_clearly_the_largest():
    for cat in quiz.BIGGER_SETS:
        kind, _, qs = quiz.build(f"Which Is Bigger: {cat.title()} #2")
        assert kind == "bigger" and len(qs) == quiz.QUESTIONS
        values = {e["answer"]: e["value"] for e in quiz._bigger_pool(cat)}
        for q in qs:
            right = q["choices"][q["correct"] - 1]
            assert right == q["answer"] and len(set(q["choices"])) == 4
            assert all(values[c] <= 0.8 * values[right] for c in q["choices"] if c != right)
            assert q["fact"].startswith(right) and not q["image"]


def test_big_numbers_read_like_words():
    assert quiz.big_number(1463865525, "population") == "1.46 billion"
    assert quiz.big_number(83491249, "population") == "83.5 million"
    assert quiz.big_number(357680, "area") == "357,680 km²"
    assert quiz.big_number(5.05e12, "economy") == "$5.05 trillion"


def test_which_is_bigger_files_and_title(tmp_path):
    quiz.generate(tmp_path, tmp_path / "v", "Which Is Bigger: Population #1", fetch=lambda *a: None)
    meta = json.loads((tmp_path / "v" / "metadata.json").read_text())["short"]
    assert meta["title"] == "Which Country Has More People? #1 | Can You Get 10/10?"
    assert "World Bank" in meta["description"]
    assert "Most people?" in (tmp_path / "v" / "quiz.csv").read_text()
