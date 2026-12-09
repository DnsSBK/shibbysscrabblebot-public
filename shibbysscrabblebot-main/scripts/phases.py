#!/usr/bin/env python3
"""Where bot a wins and loses points against bot b, by phase of the game.

Reads selfplay output made with --movelog (the `moves` lines) and splits each
game by the bag size before the move:

  opening      bag 86-60  (roughly the first three turns each)
  midgame      bag 59-21
  late         bag 20-7   (the last turns where exchanging is possible)
  pre-endgame  bag 6-1
  endgame      bag 0      (plays after the bag is empty)
  out bonus    the rack penalty or bonus when the game ends

For each phase: a's points minus b's per game, with a 95% interval over
games, and the same restricted to games a lost. Then per-turn habits: scoring
rate, bingos, exchanges and passes for each side.

  scripts/phases.py OUT.txt [OUT2.txt ...]
"""
import math
import sys

PHASES = [("opening", 60, 86), ("midgame", 21, 59), ("late", 7, 20), ("pre-endgame", 1, 6), ("endgame", 0, 0)]


def phase_of(bag):
    for name, lo, hi in PHASES:
        if lo <= bag <= hi:
            return name
    return "opening"


def parse(paths):
    games = []
    for path in paths:
        for line in open(path):
            if not line.startswith("moves"):
                continue
            body, final = line.split(":", 1)[1].rsplit("|", 1)
            fa, fb = map(int, final.split())
            turns = []
            bag = 86
            for tok in body.split():
                head, score, after = tok.split(":")
                who, kind, tiles = head[0], head[1], int(head[2:])
                turns.append((who, kind, tiles, int(score), bag))
                bag = int(after)
            games.append((turns, fa, fb))
    return games


def mean_ci(xs):
    n = len(xs)
    if n == 0:
        return 0.0, 0.0
    m = sum(xs) / n
    if n < 2:
        return m, 0.0
    sd = math.sqrt(sum((x - m) ** 2 for x in xs) / (n - 1))
    return m, 1.96 * sd / math.sqrt(n)


def main():
    games = parse(sys.argv[1:])
    if not games:
        sys.exit("no `moves` lines: run selfplay with --movelog")
    names = [p[0] for p in PHASES] + ["out bonus"]
    per_game = {n: [] for n in names}
    lost = {n: [] for n in names}
    habits = {s: {"turns": 0, "points": 0, "plays": 0, "bingos": 0, "exch": 0, "pass": 0} for s in "ab"}
    phase_turns = {s: {p[0]: [0, 0] for p in PHASES} for s in "ab"}
    for turns, fa, fb in games:
        net = {n: 0 for n in names}
        sums = {"a": 0, "b": 0}
        for who, kind, tiles, score, bag in turns:
            ph = phase_of(bag)
            net[ph] += score if who == "a" else -score
            sums[who] += score
            h = habits[who]
            h["turns"] += 1
            h["points"] += score
            phase_turns[who][ph][0] += 1
            phase_turns[who][ph][1] += score
            if kind == "P":
                h["plays"] += 1
                h["bingos"] += tiles == 7
            elif kind == "X":
                h["exch"] += 1
            else:
                h["pass"] += 1
        net["out bonus"] = (fa - fb) - (sums["a"] - sums["b"])
        for n in names:
            per_game[n].append(net[n])
            if fa < fb:
                lost[n].append(net[n])

    n_lost = len(lost["opening"])
    total = [fa - fb for _, fa, fb in games]
    m, ci = mean_ci(total)
    print(f"{len(games)} games, a lost {n_lost}; a's margin {m:+.1f} ± {ci:.1f} points/game\n")
    print(f"{'phase':<12} {'net per game (95% CI)':>24} {'in games a lost':>17}   a pts/turn  b pts/turn")
    for n in names:
        m, ci = mean_ci(per_game[n])
        ml, _ = mean_ci(lost[n])
        if n in phase_turns["a"]:
            ta, pa = phase_turns["a"][n]
            tb, pb = phase_turns["b"][n]
            rates = f"   {pa / max(ta, 1):9.1f}  {pb / max(tb, 1):10.1f}"
        else:
            rates = ""
        print(f"{n:<12} {m:+10.1f} ± {ci:<5.1f}{'':8} {ml:+12.1f}{rates}")
    print()
    print(f"{'per side':<10} {'pts/turn':>9} {'bingos/game':>12} {'exch/game':>10} {'pass/game':>10}")
    g = len(games)
    for s in "ab":
        h = habits[s]
        print(f"{s:<10} {h['points'] / max(h['turns'], 1):9.1f} {h['bingos'] / g:12.2f} {h['exch'] / g:10.2f} {h['pass'] / g:10.2f}")


if __name__ == "__main__":
    main()
