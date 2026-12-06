"""Topic ranking from the channel's own results.

The 2-day view checks (videos/growth/views.csv) say which graph Shorts did well.
From them: a score per title word and per style, used to
- reorder topics.csv once a week (growth review), best-looking topics first;
- move topics like a hit Short to the front the day the hit shows (sequels).

No guessing: a word only counts once it was in a checked Short, and a single
Short moves a word's score only a little.
"""
import csv
import math
import re
from pathlib import Path
from statistics import median

GRAPH = ("race", "pillars", "stocks", "compare", "countdown")
FRONT = 10          # rows at the top of the file (scout, growth, sequels) keep their place
HIT = 2.0           # a Short with this many times the usual 2-day views gets sequels
SEQUELS = 3
VARIETY, WINDOW = 1.5, 5  # points lost per similar topic among the last WINDOW of its style
MIN_HISTORY = 10    # checked graph Shorts needed before anything is ranked
STOP = set("""a an the of in by and or vs to for from with on at per all time ever most top
            world shorts each every year years since then now how who is are was than vs. us""".split())


def words(title: str) -> set[str]:
    """Meaning-carrying words of a title: no years, numbers, hashtags or filler."""
    title = re.sub(r"#\w+", " ", title.lower())
    return {w for w in re.findall(r"[a-z][a-z0-9'-]+", title) if w not in STOP and len(w) > 2}


def history(root: Path) -> list[dict]:
    """Checked public graph Shorts: title, style, views at 2 days."""
    try:
        with (root / "videos" / "growth" / "views.csv").open(newline="") as f:
            rows = list(csv.DictReader(f))
    except FileNotFoundError:
        return []
    return [{"title": r["title"], "style": r["style"], "views": int(r["views"] or 0)}
            for r in rows if r.get("style") in GRAPH and r.get("privacy") == "public"]


def usual(hist: list[dict]) -> float:
    return median(r["views"] for r in hist) if hist else 0.0


def scores(hist: list[dict]) -> dict[str, float]:
    """Word (and "style:<s>") -> score: mean log2(views / usual views) of the Shorts
    that had it, shrunk towards 0 when few had it. Empty until MIN_HISTORY Shorts."""
    if len(hist) < MIN_HISTORY:
        return {}
    base = max(usual(hist), 1.0)
    seen: dict[str, list[float]] = {}
    for r in hist:
        # clipped: one Short stuck at 0 views (or one viral hit) must not decide a word
        lift = max(-2.0, min(2.0, math.log2(max(r["views"], 1) / base)))
        for k in [*words(r["title"]), f"style:{r['style']}"]:
            seen.setdefault(k, []).append(lift)
    return {k: sum(v) / len(v) * len(v) / (len(v) + 1) for k, v in seen.items()}


def score(row: dict, sc: dict[str, float]) -> float:
    ws = words(row.get("title", ""))
    return sum(sc.get(w, 0.0) for w in ws) + sc.get(f"style:{row.get('style', '').lower()}", 0.0)


def _fixed(row: dict, i: int) -> bool:
    return row.get("style", "").lower() in ("quiz", "battle") or row.get("comment", "").strip().lower().startswith("pin:")


def rerank(topics: list[dict], sc: dict[str, float]) -> list[dict]:
    """Graph topics sorted best score first. Quiz rows, pinned rows and the first FRONT
    graph rows stay exactly where they are; equal scores keep their file order."""
    if not sc:
        return list(topics)
    free = [i for i, r in enumerate(topics) if not _fixed(r, i)][FRONT:]
    # greedy, best first, but a topic loses points for each of the last few chosen
    # topics of its style that shares a word with it: no week of "Largest Cities in ..."
    left = sorted(free, key=lambda i: -score(topics[i], sc))  # stable
    base = {i: score(topics[i], sc) for i in left}
    ws = {i: words(topics[i].get("title", "")) for i in left}
    best, recent = [], {}
    while left:
        def value(i):
            near = recent.get(topics[i].get("style", "").lower(), [])
            return base[i] - VARIETY * sum(bool(ws[i] & ws[j]) for j in near)
        i = max(left, key=value)  # first of equals: keeps file order
        left.remove(i)
        best.append(i)
        recent.setdefault(topics[i].get("style", "").lower(), []).append(i)
        del recent[topics[i].get("style", "").lower()][:-WINDOW]
    out = list(topics)
    for slot, i in zip(free, best):
        out[slot] = topics[i]
    return out


def similar(topics: list[dict], title: str, n: int = SEQUELS) -> list[int]:
    """Indexes of up to `n` graph topics sharing the most title words with `title`."""
    want = words(title)
    hits = [(len(want & words(r.get("title", ""))), i) for i, r in enumerate(topics)
            if r.get("style", "").lower() in GRAPH]
    hits = sorted((h for h in hits if h[0] > 0), key=lambda h: (-h[0], h[1]))
    return [i for _, i in hits[:n]]


def sequels(root: Path, batch: list[dict]) -> list[tuple[str, float, list[str]]]:
    """For each graph Short in `batch` (a 2-day check) with HIT x the usual views: move
    the most similar waiting topics to the top of topics.csv. Returns
    (hit title, times the usual, moved titles). Call before the batch is recorded."""
    import daily
    hist = history(root)
    if len(hist) < MIN_HISTORY:
        return []
    base = max(usual(hist), 1.0)
    out = []
    hits = sorted((r for r in batch if r.get("style") in GRAPH and r["views"] >= HIT * base),
                  key=lambda r: -r["views"])
    for r in hits:
        with daily.topics_lock(root):
            topics = daily.read_rows(root / "topics.csv")
            idx = similar(topics, r["title"])
            if not idx:
                continue
            moved = [topics[i] for i in idx]
            rest = [t for i, t in enumerate(topics) if i not in idx]
            daily.write_rows(root / "topics.csv", daily.TOPIC_COLS, [*moved, *rest])
        out.append((r["title"].replace(" #Shorts", ""), r["views"] / base, [m["title"] for m in moved]))
    return out
