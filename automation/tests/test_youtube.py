import json
from pathlib import Path

import youtube

META = {"main": {"title": "Largest Economies 1960-2025", "description": "Sources: World Bank",
                 "tags": ["gdp", "economy"]},
        "short": {"title": "Largest Economies", "description": "GDP race", "tags": ["gdp"]}}


def test_body_private_and_category():
    b = youtube.build_body(META["main"], short=False)
    assert b["status"] == {"privacyStatus": "private", "selfDeclaredMadeForKids": False}
    assert b["snippet"]["categoryId"] == "27"
    assert b["snippet"]["title"] == "Largest Economies 1960-2025"


def test_short_body_has_shorts_tag():
    b = youtube.build_body(META["short"], short=True)
    assert "#Shorts" in b["snippet"]["title"]
    assert "#Shorts" in b["snippet"]["description"]


def test_long_title_truncated():
    b = youtube.build_body({"title": "x" * 150, "description": "", "tags": []}, short=False)
    assert len(b["snippet"]["title"]) == 100


def test_tags_capped_500():
    b = youtube.build_body({"title": "t", "description": "", "tags": ["abcdefghij"] * 80},
                           short=False)
    assert sum(len(t) + 1 for t in b["snippet"]["tags"]) <= 500


class FakeYT:
    def __init__(self):
        self.inserted, self.thumbs = [], []

    def insert(self, path, body):
        self.inserted.append((path.name, body))
        return f"id-{path.stem}"

    def set_thumbnail(self, vid, path):
        self.thumbs.append(vid)


def video_dir(tmp_path):
    (tmp_path / "out").mkdir()
    for f in ("main.mp4", "short.mp4", "thumb.png"):
        (tmp_path / "out" / f).write_text("x")
    (tmp_path / "metadata.json").write_text(json.dumps(META))
    return tmp_path


def test_upload_resumes(tmp_path):
    d = video_dir(tmp_path)
    (d / "upload.json").write_text(json.dumps({"main": "m1"}))
    yt = FakeYT()
    out = youtube.upload_all(d, yt)
    assert [n for n, _ in yt.inserted] == ["short.mp4"]
    assert yt.thumbs == ["m1"]
    assert out == {"main": "m1", "short": "id-short", "thumbnail": True}
    assert json.loads((d / "upload.json").read_text()) == out


def test_upload_never_public(tmp_path):
    yt = FakeYT()
    youtube.upload_all(video_dir(tmp_path), yt)
    assert len(yt.inserted) == 2
    assert all(b["status"]["privacyStatus"] == "private" for _, b in yt.inserted)


def test_localized_titles_are_cleaned_and_get_shorts_tag():
    meta = {"title": "Biggest Economies", "description": "English desc", "tags": [],
            "localizations": {"de": {"title": "Größte Volkswirtschaften"}, "xx": {"title": "?"},
                              "fr": {"title": ""}, "it": "bad"}}
    b = youtube.build_body(meta, short=True)
    assert b["snippet"]["defaultLanguage"] == "en"
    assert b["localizations"] == {"de": {"title": "Größte Volkswirtschaften #Shorts",
                                         "description": "English desc\n\n#Shorts"}}
    assert b["status"]["privacyStatus"] == "private"


def test_no_localizations_no_language_fields():
    b = youtube.build_body({"title": "t", "description": "", "tags": []}, short=True)
    assert "localizations" not in b and "defaultLanguage" not in b["snippet"]


# ---- BARRACE_PUBLISH: scheduled go-live ----

from datetime import datetime, timezone  # noqa: E402

import daily  # noqa: E402


def utc(s):
    return datetime.fromisoformat(s.replace("Z", "+00:00"))


def local(y, mo, d, h, mi=0):
    return datetime(y, mo, d, h, mi).astimezone()


def test_publish_off_by_default():
    assert not daily.publish_on()


def test_schedule_spreads_from_morning(tmp_path):
    night = local(2026, 12, 4, 2, 10)
    got = [utc(youtube.Schedule(tmp_path, night).next()).astimezone() for _ in range(7)]
    assert [t.hour for t in got] == [8, 11, 14, 17, 20, 23, 8]
    assert got[0].day == 4 and got[-1].day == 5


def test_schedule_daytime_is_at_least_an_hour_out(tmp_path, monkeypatch):
    monkeypatch.setenv("BARRACE_PUBLISH_EVERY", "2")
    s = youtube.Schedule(tmp_path, local(2026, 12, 4, 13, 30))
    first, second = (utc(s.next()).astimezone() for _ in range(2))
    assert (first.hour, first.minute, second.hour) == (15, 0, 17)


def test_schedule_never_goes_back_before_last_slot(tmp_path):
    youtube.Schedule(tmp_path, local(2026, 12, 4, 2)).next()  # 08:00
    later = youtube.Schedule(tmp_path, local(2026, 12, 4, 3)).next()  # still in the night
    assert utc(later).astimezone().hour == 11


def test_body_with_publish_time_stays_private_until_then():
    b = youtube.build_body(META["short"], short=True, publish_at="2026-12-04T07:00:00Z")
    assert b["status"]["privacyStatus"] == "private"
    assert b["status"]["publishAt"] == "2026-12-04T07:00:00Z"
    assert "publishAt" not in youtube.build_body(META["short"], short=True)["status"]


def test_upload_all_schedules_and_records_time(tmp_path):
    yt = FakeYT()
    times = iter(["2026-12-04T07:00:00Z", "2026-12-04T10:00:00Z"])
    out = youtube.upload_all(video_dir(tmp_path), yt, schedule=lambda: next(times))
    assert [b["status"].get("publishAt") for _, b in yt.inserted] == [
        "2026-12-04T07:00:00Z", "2026-12-04T10:00:00Z"]
    assert out["main_at"] == "2026-12-04T07:00:00Z" and out["short_at"] == "2026-12-04T10:00:00Z"


def test_report_says_when_it_goes_public():
    row = {"title": "Largest Economies", "youtube_url": "", "theme": "", "style": "race"}
    r = daily.report(row, {"short": "abc", "short_at": "2026-12-04T07:00:00Z"}, "uploaded", "", "")
    assert r["message"].startswith("🗓 Scheduled: Largest Economies")
    assert "studio.youtube.com/video/abc" in r["message"] and "Private" in r["message"]
    plain = daily.report(row, {"short": "abc"}, "uploaded", "", "")
    assert plain["message"].startswith("✅ Ready to review")
