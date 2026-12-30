# Shibby's Scrabble Bot

A Scrabble-playing AI written from scratch in Rust with no external libraries. In a 408-game match it beat the elite bot from [Macondo](https://github.com/domino14/macondo), a leading open-source Scrabble engine, by an average of **17 points per game**.

## Results against Macondo

| Thinking time per move | Word list | Games | Won–Lost–Tied | Win rate | Average margin (95% CI) | Elo difference (95% CI) |
|---|---|---:|:---:|:---:|:---:|:---:|
| **5 s** | NWL23 | **408** | **227–180–1** | **55.8%** | **+17.2** (+8.6 to +25.8) | **+40** (+9 to +72) |
| 2 s | NWL23 | 188 | 99–88–1 | 52.9% | +9.5 (−2.6 to +21.5) | +20 (−25 to +66) |
| 0.5 s | NWL23 | 478 | 259–219–0 | 54.2% | +14.7 (+6.2 to +23.2) | +29 (0 to +59) |
| 0.5 s | ENABLE | 267 | 143–123–1 | 53.7% | +11.4 (+0.3 to +22.6) | +25 (−12 to +62) |

Times are approximate for my bot. Both bots ran on 2 threads. Games were played in pairs with the same tile order and the seats swapped, which cancels much of the luck of the draw. Win rate counts a tie as half a win.

A 95% range that stays above zero means the lead is unlikely to be luck. The 5-second match clears that bar on both points and Elo; the 2-second match does not. Macondo is often given more time than this, and I haven't tested longer limits.

## How it works

1. **Find every legal move** using a GADDAG, a compact word graph built for Scrabble.
2. **Shortlist the best** by points scored plus the value of the tiles kept, with values learned from self-play.
3. **Simulate what happens next.** The bot infers what the opponent may be holding from their last play, then plays out their reply and its own next turn up to 128 times per move by default.
4. **Play for the win.** Late in the game it picks the move most likely to win, not just the one that scores most.
5. **Search the ending.** Once the bag is empty both racks are known, so it searches ahead like a chess engine.

## What made it stronger

Each change was tested by playing the bot against a version without it.

| Change | Games | Result |
|---|---:|---|
| Valuing the tiles kept, not just the score | 600 | +33.4 points per game |
| Endgame and pre-endgame search | 258 | +21 Elo |
| Playing for win probability late in the game | 254 | +22 Elo |
| Simulation and opponent inference | 120 | +13.5 points per game (too few games to be conclusive) |
| Faster move generation | – | about 1.7× faster, with identical moves |

More than ten other ideas, some tested over thousands of games, showed no clear gain and were left out. They are all written up in the [technical notes](shibbysscrabblebot-main/TECHNICAL_NOTES.md).

## Skills shown

- **Rust and performance:** about 6,700 lines, multithreaded, no dependencies
- **AI and search:** Monte Carlo simulation, alpha-beta search, Bayesian-style inference
- **Machine learning:** move values and a win-probability model fitted on self-play games
- **Statistics:** paired experiments, confidence intervals and sequential testing (SPRT)
- **Testing:** 22 passing unit tests, plus a check that moves and scores match the original Python prototype

## Try it

You need [Rust](https://rustup.rs) and a word list with one word per line. This uses the free ENABLE list:

```bash
git clone https://github.com/DnsSBK/shibbysscrabblebot-public
cd shibbysscrabblebot-public/shibbysscrabblebot-main
curl -L -o words.txt https://raw.githubusercontent.com/dolph/dictionary/master/enable1.txt
cargo build --release

# Best moves for a rack on a sample board (? is a blank)
./target/release/scrabble-bot words.txt analyze --board examples/midgame.txt --rack "AEDLOT?"

# Watch it play a basic highest-score bot
./target/release/scrabble-bot words.txt selfplay --games 4 --a sim2 --b greedy
```
