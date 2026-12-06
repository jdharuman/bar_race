"""2-day view check: after each nightly run, Telegram gets the views of the Shorts
uploaded two nights earlier, next to earlier batches at the same age.

Read-only (the stats login, automation/stats.py); costs 3 API units. Each check is
kept in videos/growth/views.csv so later batches have something to compare with.
"""
import csv
from datetime import date, datetime, timedelta
from pathlib import Path

AGE_DAYS = 2
COLS = ["batch", "video_id", "title", "style", "privacy", "views", "checked"]
COMPARE = 7  # earlier batches shown


def log_path(root: Path) -> Path:
    return root / "videos" / "growth" / "views.csv"


def local_day(published_at: str) -> date:
    """Batch day of an upload: its local date (the run starts after midnight)."""
    return datetime.fromisoformat(published_at.replace("Z", "+00:00")).astimezone().date()


def fetch(root: Path) -> list[dict]:
    """The channel's latest 50 uploads: id, title, local upload day, privacy, views."""
    import stats
    from googleapiclient.discovery import build
    yt = build("youtube", "v3", credentials=stats._creds(), cache_discovery=False)
    ch = yt.channels().list(part="contentDetails", mine=True).execute()["items"][0]
    uploads = ch["contentDetails"]["relatedPlaylists"]["uploads"]
    items = yt.playlistItems().list(part="contentDetails", playlistId=uploads,
                                    maxResults=50).execute()["items"]
    ids = [i["contentDetails"]["videoId"] for i in items]
    if not ids:
        return []
    kinds = stats.kinds(root)
    out = []
    for v in yt.videos().list(part="snippet,statistics,status", id=",".join(ids)).execute()["items"]:
        kind, style = kinds.get(v["id"], ("?", ""))
        out.append({"video_id": v["id"], "title": v["snippet"]["title"],
                    "day": local_day(v["snippet"]["publishedAt"]), "kind": kind, "style": style,
                    "privacy": v["status"]["privacyStatus"],
                    "views": int(v["statistics"].get("viewCount", 0))})
    return out


def history(root: Path) -> dict[str, int]:
    """Batch day -> total views at the 2-day check, from earlier checks."""
    totals = {}
    try:
        with log_path(root).open(newline="") as f:
            for r in csv.DictReader(f):
                totals[r["batch"]] = totals.get(r["batch"], 0) + int(r["views"] or 0)
    except FileNotFoundError:
        pass
    return totals


def record(root: Path, batch: date, rows: list[dict], now: datetime) -> None:
    path = log_path(root)
    path.parent.mkdir(parents=True, exist_ok=True)
    new = not path.exists()
    with path.open("a", newline="") as f:
        w = csv.DictWriter(f, COLS, extrasaction="ignore")
        if new:
            w.writeheader()
        for r in rows:
            w.writerow({**r, "batch": batch.isoformat(), "checked": now.isoformat(timespec="minutes")})


def _short_day(d: str) -> str:
    return date.fromisoformat(d).strftime("%-d %b")


def message(batch: date, rows: list[dict], earlier: dict[str, int]) -> str:
    total = sum(r["views"] for r in rows)
    lines = [f"📊 Views after 2 days: Shorts uploaded {batch.strftime('%-d %b')}", ""]
    for r in sorted(rows, key=lambda r: -r["views"]):
        tag = f" ({r['style']})" if r["style"] else ""
        lock = " 🔒 still private" if r["privacy"] != "public" else ""
        lines.append(f"• {r['views']:,} {r['title'].replace(' #Shorts', '')}{tag}{lock}")
    lines += ["", f"Total {total:,} (about {round(total / len(rows)):,} per Short)."]
    prev = sorted((d, v) for d, v in earlier.items() if d < batch.isoformat())[-COMPARE:]
    if prev:
        avg = round(sum(v for _, v in prev) / len(prev))
        trend = "above" if total > avg * 1.1 else "below" if total < avg * 0.9 else "about the same as"
        lines.append(f"That's {trend} the earlier batches (average {avg:,}): "
                     + " · ".join(f"{_short_day(d)} {v:,}" for d, v in prev))
    else:
        lines.append("First check, so no earlier batches to compare with yet.")
    private = sum(r["privacy"] != "public" for r in rows)
    if private:
        lines.append(f"{private} of them still private, so they can't get views yet.")
    return "\n".join(lines)


def check(root: Path, today: date, fetch_fn=fetch, notify=None, now=None) -> int:
    """Report the batch uploaded AGE_DAYS before `today` (once; later calls are no-ops)."""
    import daily
    notify = notify or daily.send_telegram
    batch = today - timedelta(days=AGE_DAYS)
    earlier = history(root)
    if batch.isoformat() in earlier:
        return 0
    rows = [r for r in fetch_fn(root) if r["day"] == batch and r["kind"] != "main"]
    if not rows:
        return 0
    import rank
    moved = rank.sequels(root, rows)  # before record(): the batch isn't its own baseline
    record(root, batch, rows, (now or datetime.now)())
    text = message(batch, rows, earlier)
    for title, times, topics in moved:
        text += (f"\n\n🔁 {title} got {times:.1f}× the usual views. Moved up next: "
                 + " · ".join(topics))
    notify(text)
    return 0


# ---- weekly before/after report ----

CHANGE = date(2026, 12, 4)  # first night of the new Shorts (hook, 38 s, sound, ranked topics)
GRAPH = ("race", "pillars", "stocks", "compare", "countdown")


def _avg(xs) -> float | None:
    xs = [x for x in xs if x is not None]
    return sum(xs) / len(xs) if xs else None


def _fmt(x, unit="") -> str:
    return "–" if x is None else f"{x:,.0f}{unit}"


def _change(a, b) -> str:
    if not a or b is None:
        return ""
    return f" ({(b - a) / a * 100:+.0f}%)"


def compare_message(checks: list[dict], table: list[dict], cut: date = CHANGE) -> str | None:
    """Before/after `cut`: views at the 2-day check (same age for every Short) from
    views.csv rows, and % watched / seconds watched from the Analytics table.
    None until at least one batch after the change has been checked."""
    after = [r for r in checks if r["batch"] >= cut.isoformat()]
    before = [r for r in checks if r["batch"] < cut.isoformat()]
    if not after or not before:
        return None
    lines = [f"📈 Before vs after the new Shorts ({cut.strftime('%-d %b')})", "",
             "Views per Short at the 2-day check (before → after):"]
    groups = [("All Shorts", lambda r: True), ("Graphs", lambda r: r["style"] in GRAPH),
              ("Quizzes", lambda r: r["style"] == "quiz"),
              ("Flag battles", lambda r: r["style"] == "battle")]
    for name, f in groups:
        if not any(f(r) for r in before + after):
            continue
        a, b = (_avg(int(r["views"] or 0) for r in g if f(r)) for g in (before, after))
        n = sum(1 for r in after if f(r))
        lines.append(f"• {name}: {_fmt(a)} → {_fmt(b)}{_change(a, b)}, {n} new Shorts")
    shorts = [r for r in table if r["kind"] == "short" and r["privacy"] == "public"]
    old = [r for r in shorts if r["published"] < cut.isoformat()]
    new = [r for r in shorts if r["published"] >= cut.isoformat()]
    if old and new:
        lines += ["", "How long people watch (last 28 days):"]
        for name, key, unit in (("Watched", "avg_pct_viewed", "%"), ("Seconds", "avg_seconds", " s")):
            a, b = _avg(r[key] for r in old), _avg(r[key] for r in new)
            lines.append(f"• {name}: {_fmt(a, unit)} → {_fmt(b, unit)}{_change(a, b)}")
        a, b = (sum(r["subs_gained"] for r in g) / max(sum(r["views"] for r in g), 1) * 1000 for g in (old, new))
        lines.append(f"• Subscribers per 1,000 views: {a:.1f} → {b:.1f}")
    days = len({r["batch"] for r in after})
    lines += ["", f"Based on {days} night{'' if days == 1 else 's'} since the change"
              + ("; too few to trust yet." if days < 5 else ".")
              + " Shorts scheduled later in the day have had fewer hours when checked."]
    return "\n".join(lines)


def weekly(root: Path, today: date, table_fn=None, notify=None) -> int:
    """Mondays, once: send the before/after comparison. Read-only."""
    import daily
    if today.weekday() != 0:
        return 0
    mark = log_path(root).with_name(f"compare-{today.isoformat()}.txt")
    if mark.exists():
        return 0
    try:
        with log_path(root).open(newline="") as f:
            checks = list(csv.DictReader(f))
    except FileNotFoundError:
        return 0
    if table_fn is None:
        import stats
        table_fn = lambda: stats.video_table(stats.collect(root, 28))  # noqa: E731
    text = compare_message(checks, table_fn())
    if text:
        (notify or daily.send_telegram)(text)
        mark.write_text(text + "\n")
    return 0
