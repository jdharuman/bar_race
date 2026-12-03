"""Topic ranking from 2-day views, and sequels of a hit."""
import csv

import daily
import rank
import views


def hist_file(root, rows):
    p = root / "videos" / "growth" / "views.csv"
    p.parent.mkdir(parents=True)
    with p.open("w", newline="") as f:
        w = csv.DictWriter(f, views.COLS)
        w.writeheader()
        for title, style, n in rows:
            w.writerow({"batch": "2026-11-25", "video_id": title, "title": title, "style": style,
                        "privacy": "public", "views": n, "checked": "x"})


def row(style, title, comment=""):
    return {"style": style, "title": title, "youtube_url": "", "comment": comment, "look": "", "theme": ""}


HIST = ([("Biggest Economies 1960-2025 #Shorts", "race", 1200), ("Richest People in the World #Shorts", "race", 900),
         ("Largest Economies in Europe #Shorts", "race", 500)]
        + [(f"Minimum Wage Germany France {i} #Shorts", "compare", 40) for i in range(4)]
        + [(f"Plain Topic {i} #Shorts", "pillars", 200) for i in range(5)]
        + [("Guess the Flag: Europe #1 #Shorts", "quiz", 5000)])


def test_words_drop_filler_years_and_hashtags():
    assert rank.words("Largest Economies in the World 1960–2025 #Shorts") == {"largest", "economies"}


def test_no_ranking_before_enough_history(tmp_path):
    hist_file(tmp_path, HIST[:3])
    assert rank.scores(rank.history(tmp_path)) == {}
    t = [row("race", "A"), row("race", "B")]
    assert rank.rerank(t, {}) == t


def test_scores_follow_views_and_ignore_quizzes(tmp_path):
    hist_file(tmp_path, HIST)
    sc = rank.scores(rank.history(tmp_path))
    assert sc["economies"] > 0 > sc["wage"]
    assert "flag" not in sc
    assert rank.score(row("race", "Largest Economies in Asia"), sc) > rank.score(row("compare", "Minimum Wage in Asia"), sc)


def test_rerank_keeps_front_pinned_and_quiz_rows(tmp_path):
    hist_file(tmp_path, HIST)
    sc = rank.scores(rank.history(tmp_path))
    front = [row("race", f"Front {i}") for i in range(rank.FRONT)]
    t = [*front, row("compare", "Minimum Wage in Italy"), row("quiz", "Guess the Flag: Asia #9"),
         row("compare", "Minimum Wage in Spain", "pin: test"), row("race", "Largest Economies in Asia")]
    out = [r["title"] for r in rank.rerank(t, sc)]
    assert out[:rank.FRONT] == [r["title"] for r in front]
    assert out[rank.FRONT:] == ["Largest Economies in Asia", "Guess the Flag: Asia #9",
                                "Minimum Wage in Spain", "Minimum Wage in Italy"]


def test_hit_moves_similar_topics_up_and_says_so(tmp_path):
    hist_file(tmp_path, HIST)
    daily.write_rows(tmp_path / "topics.csv", daily.TOPIC_COLS,
                     [row("pillars", "Tallest Statues"), row("race", "Largest Economies in Asia"),
                      row("quiz", "Guess the Flag: Economies #1"), row("race", "Richest Economies per Person")])
    batch = [{"title": "Biggest Economies in Africa #Shorts", "style": "race", "views": 900},
             {"title": "Tallest Statues Ever #Shorts", "style": "pillars", "views": 150}]
    moved = rank.sequels(tmp_path, batch)
    assert [(m[0], m[2]) for m in moved] == [
        ("Biggest Economies in Africa", ["Largest Economies in Asia", "Richest Economies per Person"])]
    assert [r["title"] for r in daily.read_rows(tmp_path / "topics.csv")] == [
        "Largest Economies in Asia", "Richest Economies per Person", "Tallest Statues", "Guess the Flag: Economies #1"]
