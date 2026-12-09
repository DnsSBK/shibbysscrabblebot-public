//! An outside engine as a player, spoken to over SIU (the UCI-like protocol of
//! Macondo's engine, `macondo-zig`), so the bot can be measured against it.
//!
//! The engine is found through environment variables: `MACONDO_BIN` (its
//! binary) and `MACONDO_DATA` (a Macondo data folder holding
//! `lexica/gaddag/<LEX>.kwg` and `<LEX>.klv2`, letter distributions and
//! strategy files). `MACONDO_LEX` names the lexicon (default `ENABLE`); it
//! must hold the same words as the word list the bot was started with. Each game in flight borrows an engine process from a pool, so
//! several games can run at once.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Mutex;

use crate::board::{generate_moves, Board, Move, SIZE};
use crate::gaddag::Gaddag;
use crate::strategy::{Action, OppAction, OppLast};
use crate::tiles::*;

pub struct Engine {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Engine {
    fn start(threads: usize) -> Engine {
        let bin = std::env::var("MACONDO_BIN").unwrap_or_else(|_| panic!("set MACONDO_BIN to the macondo-zig binary"));
        let data = std::env::var("MACONDO_DATA").unwrap_or_else(|_| panic!("set MACONDO_DATA to a Macondo data folder"));
        let mut child = Command::new(&bin)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("cannot start {bin}: {e}"));
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut e = Engine { child, stdin, stdout };
        e.send("siu");
        e.read_until("siuok");
        e.send(&format!("setoption name DataPath value {data}"));
        e.send(&format!("setoption name Lexicon value {}", lexicon()));
        e.send(&format!("setoption name Threads value {threads}"));
        e.send("isready");
        e.read_until("readyok");
        e
    }

    fn send(&mut self, line: &str) {
        writeln!(self.stdin, "{line}").expect("engine closed its input");
        self.stdin.flush().expect("engine closed its input");
    }

    /// Reads lines up to one starting with `prefix` and returns it. An error
    /// line from the engine is fatal: the position or a move was refused.
    fn read_until(&mut self, prefix: &str) -> String {
        let mut line = String::new();
        loop {
            line.clear();
            if self.stdout.read_line(&mut line).expect("engine output") == 0 {
                panic!("engine exited while waiting for {prefix}");
            }
            let l = line.trim_end();
            if l.starts_with(prefix) {
                return l.to_string();
            }
            if l.starts_with("info string error") || l.starts_with("error") {
                panic!("engine refused: {l}");
            }
        }
    }

    /// `go auto` (the elite bot's turn) on this CGP: the engine's chosen move.
    fn best_move(&mut self, cgp: &str, movetime_ms: u64) -> String {
        self.send(&format!("position cgp {cgp}"));
        self.send(&format!("go auto movetime {movetime_ms}"));
        self.read_until("bestmove ").trim_start_matches("bestmove ").to_string()
    }
}

/// The engine's lexicon name, from `MACONDO_LEX` (default `ENABLE`).
fn lexicon() -> String {
    std::env::var("MACONDO_LEX").unwrap_or_else(|_| "ENABLE".to_string())
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = writeln!(self.stdin, "quit");
        let _ = self.child.wait();
    }
}

/// An SIU engine as a player: `movetime_ms` per turn, `threads` each.
pub struct Siu {
    pub movetime_ms: u64,
    pub threads: usize,
    pool: Mutex<Vec<Engine>>,
}

impl Siu {
    pub fn new(movetime_ms: u64, threads: usize) -> Siu {
        Siu { movetime_ms, threads, pool: Mutex::new(Vec::new()) }
    }

    /// The engine's move for the player to move, who holds `rack` and leads by
    /// `spread`; `opp_last` lets it read the opponent's leave.
    pub fn choose(&self, g: &Gaddag, board: &Board, rack: &Rack, spread: i32, scoreless: usize, opp_last: Option<&OppLast>) -> Option<Action> {
        let mut engine = self.pool.lock().unwrap().pop().unwrap_or_else(|| Engine::start(self.threads));
        let text = engine.best_move(&cgp(board, rack, spread, scoreless, opp_last), self.movetime_ms);
        self.pool.lock().unwrap().push(engine);
        let action = parse_move(g, board, rack, &text);
        if action.is_none() {
            panic!("engine move {text:?} is not legal for rack {rack} on\n{board}");
        }
        action
    }
}

/// The position for the player to move, in CGP. The opponent's rack is left
/// unknown; scores carry only the spread, which is all the engine weighs.
pub fn cgp(board: &Board, rack: &Rack, spread: i32, scoreless: usize, opp_last: Option<&OppLast>) -> String {
    let mut rows = Vec::with_capacity(SIZE);
    for r in 0..SIZE {
        let mut row = String::new();
        let mut empties = 0;
        for c in 0..SIZE {
            let sq = board.grid[r][c];
            if sq == EMPTY {
                empties += 1;
                continue;
            }
            if empties > 0 {
                row += &empties.to_string();
                empties = 0;
            }
            row.push(sq_char(sq));
        }
        if empties > 0 {
            row += &empties.to_string();
        }
        rows.push(row);
    }
    let (mine, theirs) = if spread >= 0 { (spread, 0) } else { (0, -spread) };
    let mut s = format!("{} {rack}/ {mine}/{theirs} {scoreless} lex {}; ld english;", rows.join("/"), lexicon());
    if let Some(OppLast { board_before, action: OppAction::Play(m) }) = opp_last {
        s += &format!(" lm {} {};", notation(board_before, m), m.score);
    }
    s
}

/// A play in SIU notation: `8G.S(CAT)TER`, through tiles in parentheses.
pub fn notation(board_before: &Board, m: &Move) -> String {
    let mut w = String::new();
    let mut open = false;
    for (i, &sq) in m.word.iter().enumerate() {
        let (r, c) = if m.horizontal { (m.row, m.col + i) } else { (m.row + i, m.col) };
        let through = board_before.grid[r][c] != EMPTY;
        if through && !open {
            w.push('(');
        } else if !through && open {
            w.push(')');
        }
        open = through;
        w.push(sq_char(sq));
    }
    if open {
        w.push(')');
    }
    format!("{}.{w}", m.coord())
}

/// The engine's move as one of ours: a pass, an exchange, or the legal play
/// with the same square and word.
pub fn parse_move(g: &Gaddag, board: &Board, rack: &Rack, text: &str) -> Option<Action> {
    if text == "pass" {
        return Some(Action::Pass);
    }
    if let Some(tiles) = text.strip_prefix("ex.") {
        let r = Rack::parse(tiles).ok()?;
        return (r.minus(rack).is_empty() && r.len() > 0).then_some(Action::Exchange(r));
    }
    let (coord, word) = text.split_once('.')?;
    let word: String = word.chars().filter(|&ch| ch != '(' && ch != ')').collect();
    generate_moves(g, board, rack).into_iter().find(|m| m.coord() == coord && m.word_string() == word).map(Action::Play)
}
