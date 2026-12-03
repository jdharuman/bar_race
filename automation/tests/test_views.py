from datetime import date, datetime

import views


def _rows():
    return [{"video_id": "a", "title": "Richest People #Shorts", "day": date(2026, 11, 25),
             "kind": "short", "style": "race", "privacy": "public", "views": 870},
            {"video_id": "b", "title": "Guess the Flag: Asia #1 | Can You Get 10/10? #Shorts",
             "day": date(2026, 11, 25), "kind": "short", "style": "quiz", "privacy": "private",
             "views": 0},
            {"video_id": "c", "title": "Other day #Shorts", "day": date(2026, 11, 26),
             "kind": "short", "style": "race", "privacy": "public", "views": 5}]


def test_reports_the_batch_from_two_days_ago_once(tmp_path):
    sent = []
    views.check(tmp_path, date(2026, 11, 27), fetch_fn=lambda root: _rows(), notify=sent.append,
                now=lambda: datetime(2026, 11, 27, 6, 0))
    assert len(sent) == 1
    msg = sent[0]
    assert "uploaded 25 Nov" in msg and "870 Richest People (race)" in msg
    assert "Other day" not in msg and "still private" in msg and "First check" in msg
    views.check(tmp_path, date(2026, 11, 27), fetch_fn=lambda root: _rows(), notify=sent.append)
    assert len(sent) == 1  # already reported
    assert views.history(tmp_path) == {"2026-11-25": 870}


def test_compares_with_earlier_batches(tmp_path):
    sent = []
    views.check(tmp_path, date(2026, 11, 27), fetch_fn=lambda root: _rows(), notify=sent.append)
    views.check(tmp_path, date(2026, 11, 28), fetch_fn=lambda root: _rows(), notify=sent.append)
    assert "below the earlier batches (average 870): 25 Nov 870" in sent[1]


def test_nothing_uploaded_that_day_sends_nothing(tmp_path):
    sent = []
    views.check(tmp_path, date(2026, 12, 9), fetch_fn=lambda root: _rows(), notify=sent.append)
    assert sent == []


def _check(batch, style, n):
    return {"batch": batch, "style": style, "views": str(n)}


def _row(published, pct, secs, views=100, subs=0):
    return {"kind": "short", "privacy": "public", "published": published, "avg_pct_viewed": pct,
            "avg_seconds": secs, "views": views, "subs_gained": subs}


def test_compare_needs_a_batch_after_the_change():
    assert views.compare_message([_check("2026-11-30", "race", 100)], []) is None


def test_compare_shows_before_and_after():
    checks = [_check("2026-11-30", "race", 100), _check("2026-11-30", "quiz", 300),
              _check("2026-12-04", "race", 300), _check("2026-12-05", "quiz", 300)]
    table = [_row("2026-11-30", 50.0, 30, 1000, 1), _row("2026-12-05", 80.0, 31, 1000, 3)]
    t = views.compare_message(checks, table)
    assert "• All Shorts: 200 → 300 (+50%), 2 new Shorts" in t
    assert "• Graphs: 100 → 300 (+200%), 1 new Shorts" in t
    assert "• Watched: 50% → 80% (+60%)" in t
    assert "Subscribers per 1,000 views: 1.0 → 3.0" in t and "too few to trust yet" in t


def test_weekly_report_goes_out_once_on_mondays(tmp_path):
    from datetime import date
    p = views.log_path(tmp_path)
    p.parent.mkdir(parents=True)
    p.write_text("batch,video_id,title,style,privacy,views,checked\n"
                 "2026-11-30,a,A,race,public,100,x\n2026-12-04,b,B,race,public,200,x\n")
    sent = []
    table = lambda: []  # noqa: E731
    assert views.weekly(tmp_path, date(2026, 12, 8), table, sent.append) == 0 and not sent  # a Tuesday
    views.weekly(tmp_path, date(2026, 12, 7), table, sent.append)
    views.weekly(tmp_path, date(2026, 12, 7), table, sent.append)
    assert len(sent) == 1 and "100 → 200" in sent[0]
