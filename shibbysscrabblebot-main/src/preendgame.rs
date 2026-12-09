//! Pre-endgame solver for 1–6 tiles in the bag (in the spirit of Macondo's PEG solver).
//!
//! With few tiles left, the opponent's rack and the bag together are the unseen
//! pool. Instead of sampling 64 racks, this enumerates **every distinct split**
//! of the pool into (opponent rack, bag), weighted by how many tile combinations
//! produce it. For each candidate and split:
//!
//! 1. I play the candidate (or pass) and draw. If I draw fewer tiles than the bag
//!    holds, every distinct draw is enumerated too.
//! 2. If the bag is now empty, both racks are known: the endgame solver
//!    (`endgame.rs`) values the rest of the game with the opponent to move.
//! 3. Otherwise the opponent replies with their best score + leave play and
//!    draws. If that empties the bag, the endgame solver runs with me to move;
//!    if tiles are still left, the position is valued statically (score + leave).
//!
//! A candidate's value is its expected final spread over all splits. The time
//! budget is shared out over every evaluation; each endgame search always
//! finishes its greedy playout, and deepens while its slice of time lasts.

use crate::board::{best_by, generate_moves, score_plus_leave, Analysis, Board};
use crate::endgame;
use crate::gaddag::Gaddag;
use crate::leave::LeaveModel;
use crate::rng::Rng;
use crate::strategy::{par_map, Action, Config, Evaluation};
use crate::tiles::*;
use std::time::{Duration, Instant};

/// Every distinct sub-multiset of `pool` with `k` tiles, weighted by the number
/// of ways to draw it: prod_i C(pool_i, sub_i).
pub fn sub_multisets(pool: &Rack, k: usize) -> Vec<(Rack, f64)> {
    fn choose(n: u8, k: u8) -> f64 {
        (0..k).fold(1.0, |acc, i| acc * (n - i) as f64 / (i + 1) as f64)
    }
    fn rec(pool: &Rack, i: usize, left: usize, cur: &mut Rack, w: f64, out: &mut Vec<(Rack, f64)>) {
        if left == 0 {
            out.push((*cur, w));
            return;
        }
        if i == 27 {
            return;
        }
        for n in (0..=pool.counts[i].min(left as u8)).rev() {
            cur.counts[i] = n;
            rec(pool, i + 1, left - n as usize, cur, w * choose(pool.counts[i], n), out);
        }
        cur.counts[i] = 0;
    }
    let mut out = Vec::new();
    if k <= pool.len() {
        rec(pool, 0, k, &mut Rack::default(), 1.0, &mut out);
    }
    out
}

/// Expected rest-of-game spread for `racks[0]`, who is to move, with both racks
/// known and `bag` left to draw from. The mover considers their best `width`
/// moves by score + leave (plus passing when `width` > 1) and takes the best;
/// each move's draw is averaged over every distinct draw. Replies further down
/// are greedy (width 1). Once the bag is empty the endgame solver takes over;
/// when `depth` runs out first, the position is valued by the two leaves.
#[allow(clippy::too_many_arguments)]
fn turn_value(
    g: &Gaddag,
    leaves: &LeaveModel,
    board: &Board,
    racks: [Rack; 2],
    bag: &Rack,
    passes: u8,
    depth: u32,
    width: usize,
    deadline: Instant,
) -> f64 {
    if bag.is_empty() {
        return endgame::solve(g, board, racks, 0, passes, deadline, 0, 20).value as f64;
    }
    if depth == 0 {
        return leaves.value(&racks[0]) - leaves.value(&racks[1]);
    }
    let bl = bag.len();
    let n = racks[0].len();
    let mut moves: Vec<(f64, crate::board::Move)> = generate_moves(g, board, &racks[0])
        .into_iter()
        .map(|m| {
            let kept = racks[0].minus(&m.used());
            (m.score as f64 + leaves.term(&kept, bl.saturating_sub(n - kept.len())), m)
        })
        .collect();
    moves.sort_by(|a, b| b.0.total_cmp(&a.0));
    moves.truncate(width.max(1));
    let opts = moves.len() + (width > 1 || moves.is_empty()) as usize;
    let mut best = f64::NEG_INFINITY;
    for (j, (_, m)) in moves.iter().enumerate() {
        let now = Instant::now();
        let dl = now + deadline.saturating_duration_since(now) / (opts - j) as u32;
        let kept = racks[0].minus(&m.used());
        let board2 = board.with_move(m);
        let k = m.tiles.len();
        let draws = if k >= bl { vec![(*bag, 1.0)] } else { sub_multisets(bag, k) };
        let wsum: f64 = draws.iter().map(|d| d.1).sum();
        let mut acc = 0.0;
        for (i, (drawn, w)) in draws.iter().enumerate() {
            let now = Instant::now();
            let sl = now + dl.saturating_duration_since(now) / (draws.len() - i) as u32;
            acc += w * -turn_value(g, leaves, &board2, [racks[1], kept.plus(drawn)], &bag.minus(drawn), 0, depth - 1, 1, sl);
        }
        best = best.max(m.score as f64 + acc / wsum);
    }
    if width > 1 || moves.is_empty() {
        // pass (or no move at all)
        best = best.max(-turn_value(g, leaves, board, [racks[1], racks[0]], bag, passes + 1, depth - 1, 1, deadline));
    }
    best
}

/// (expected final spread, win probability) of `e.action` for one (opponent rack, bag) split.
#[allow(clippy::too_many_arguments)]
fn eval_split(
    g: &Gaddag,
    leaves: &LeaveModel,
    board: &Board,
    e: &Evaluation,
    opp: &Rack,
    bag: &Rack,
    spread: f64,
    deadline: Instant,
    replies: usize,
) -> (f64, f64) {
    let b = bag.len();
    let (board1, score, passes, my_draw) = match &e.action {
        Action::Play(m) => (board.with_move(m), m.score, 0, (RACK_SIZE - e.leave.len()).min(b)),
        _ => (board.clone(), 0, 1, 0),
    };
    let draws = if my_draw == b {
        vec![(*bag, 1.0)]
    } else if my_draw == 0 {
        vec![(Rack::default(), 1.0)]
    } else {
        sub_multisets(bag, my_draw)
    };
    let wsum: f64 = draws.iter().map(|d| d.1).sum();
    let (mut total, mut wins) = (0.0, 0.0);
    for (i, (drawn, w)) in draws.iter().enumerate() {
        let now = Instant::now();
        let slice = deadline.saturating_duration_since(now) / (draws.len() - i) as u32;
        let dl = now + slice;
        let mine = e.leave.plus(drawn);
        let left = bag.minus(drawn);
        let v = if replies > 0 && !left.is_empty() {
            // the opponent picks the best of their top replies; play on until the bag is empty
            score as f64 - turn_value(g, leaves, &board1, [*opp, mine], &left, passes, 3, replies, dl)
        } else if left.is_empty() {
            let sol = endgame::solve(g, &board1, [mine, *opp], 1, passes, dl, 0, 20);
            score as f64 - sol.value as f64
        } else {
            let an = Analysis::new(&board1, g);
            let bl = left.len();
            let n = opp.len();
            let reply = best_by(g, &an, opp, score_plus_leave(|l| leaves.term(l, bl.saturating_sub(n - l.len()))));
            match reply {
                None => score as f64 + leaves.value(&mine) - leaves.value(opp),
                Some((om, _)) => {
                    let kept = opp.minus(&om.used());
                    if om.tiles.len() >= bl {
                        // they empty the bag: endgame with me to move
                        let board2 = board1.with_move(&om);
                        let sol = endgame::solve(g, &board2, [mine, kept.plus(&left)], 0, 0, dl, 0, 20);
                        (score - om.score) as f64 + sol.value as f64
                    } else {
                        (score - om.score) as f64 + leaves.value(&mine) - leaves.value(&kept)
                    }
                }
            }
        };
        total += w * v;
        wins += w * if spread + v > 0.0 {
            1.0
        } else if spread + v < 0.0 {
            0.0
        } else {
            0.5
        };
    }
    (total / wsum, wins / wsum)
}

/// Value each candidate by its expected final spread. Returns the number of
/// (weighted) splits used per candidate.
pub fn evaluate(
    g: &Gaddag,
    leaves: &LeaveModel,
    board: &Board,
    pool: &Rack,
    cands: &mut [Evaluation],
    spread: f64,
    cfg: &Config,
) -> usize {
    let opp_size = RACK_SIZE.min(pool.len());
    let mut splits = sub_multisets(pool, opp_size);
    if splits.len() > cfg.peg_max_splits {
        // Too many to enumerate in time: resample by weight.
        let mut rng = Rng::new(cfg.seed ^ 0x9E6);
        let total: f64 = splits.iter().map(|s| s.1).sum();
        let picked: Vec<(Rack, f64)> = (0..cfg.peg_max_splits)
            .map(|_| {
                let mut x = rng.unit() * total;
                for s in &splits {
                    x -= s.1;
                    if x <= 0.0 {
                        return (s.0, 1.0);
                    }
                }
                (splits[splits.len() - 1].0, 1.0)
            })
            .collect();
        splits = picked;
    }
    let wsum: f64 = splits.iter().map(|s| s.1).sum();
    let threads = cfg.threads.max(1);
    let per_cand = Duration::from_millis(cfg.peg_ms) * threads.min(cands.len()).max(1) as u32 / cands.len().max(1) as u32;

    let values = par_map(cands, threads, |e| {
        let start = Instant::now();
        let deadline = start + per_cand;
        let (mut acc, mut wins) = (0.0, 0.0);
        for (j, (opp, w)) in splits.iter().enumerate() {
            let now = Instant::now();
            let slice = deadline.saturating_duration_since(now) / (splits.len() - j) as u32;
            let (v, p) = eval_split(g, leaves, board, e, opp, &pool.minus(opp), spread, now + slice, cfg.peg_replies);
            acc += w * v;
            wins += w * p;
        }
        (acc / wsum, wins / wsum)
    });
    for (e, (v, p)) in cands.iter_mut().zip(values) {
        e.my_points = v;
        e.equity = v;
        e.win = p;
        e.samples = splits.len();
    }
    splits.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_weights_count_combinations() {
        // AAB, choose 2: AA (1 way), AB (2 ways) -> total C(3,2) = 3
        let s = sub_multisets(&Rack::parse("AAB").unwrap(), 2);
        assert_eq!(s.len(), 2);
        assert_eq!(s.iter().map(|x| x.1).sum::<f64>(), 3.0);
        // total weight is always C(n, k)
        let pool = Rack::parse("EEEIRSTT?").unwrap();
        let total: f64 = sub_multisets(&pool, 7).iter().map(|x| x.1).sum();
        assert_eq!(total, 36.0); // C(9, 7)
    }
}
