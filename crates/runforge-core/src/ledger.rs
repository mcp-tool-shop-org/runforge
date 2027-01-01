//! The weighing ledger. What was measured, kept beside the model notes.
//!
//! A model note is a paraphrase. The ledger keeps the numbers the weighing
//! measured, so a later report can set these runs beside earlier runs of the
//! same recipe or the same method. It lives in the same memory file as the
//! notes, under its own key. It is not a database, and nothing leaves the disk.

use std::collections::BTreeSet;
use std::io::{self, ErrorKind};
use std::path::Path;
use workbench::{BenchState, Hypothesis, LearnedTool, Workbench};

use serde_json::{Map, Value};

use crate::series::{Board, MEMORY_FILE, fingerprint, read_board};
use crate::weigh::weigh;

const KEY: &str = "weighings";
const KEEP: usize = 40;
const SHOWN: usize = 3;

/// One run as the weighing measured it.
#[derive(Clone, Debug, PartialEq)]
pub struct RunMark {
    pub name: String,
    pub low: f64,
    pub at: f64,
    pub median: f64,
    pub q1: f64,
    pub q3: f64,
    pub last: Option<f64>,
}

/// One weighing of one set of runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Weighed {
    /// The UTC day this set was first weighed with these numbers.
    pub date: String,
    pub fingerprint: String,
    pub runs: Vec<RunMark>,
    pub abstain: bool,
    /// Each run's identity (seed and first samples). Empty in records kept before identities.
    pub ids: Vec<String>,
}

impl Weighed {
    /// The recipe plus the runs' identities. An older record without identities falls back to run names.
    fn key(&self) -> String {
        let mut parts: Vec<&str> = if self.ids.is_empty() {
            self.runs.iter().map(|run| run.name.as_str()).collect()
        } else {
            self.ids.iter().map(String::as_str).collect()
        };
        parts.sort_unstable();
        format!("{}\n{}", self.fingerprint, parts.join("\n"))
    }

    fn same_numbers(&self, other: &Weighed) -> bool {
        self.runs == other.runs && self.abstain == other.abstain
    }

    pub fn method(&self) -> Option<Value> {
        recipe_field(&self.fingerprint, "method")
    }

    /// The run with the deepest single sample.
    pub fn deepest(&self) -> Option<&RunMark> {
        self.runs.iter().min_by(|a, b| a.low.total_cmp(&b.low))
    }

    /// Lowest and highest window middle.
    pub fn middles(&self) -> Option<(f64, f64)> {
        let low = self
            .runs
            .iter()
            .map(|run| run.median)
            .fold(f64::INFINITY, f64::min);
        let high = self
            .runs
            .iter()
            .map(|run| run.median)
            .fold(f64::NEG_INFINITY, f64::max);
        (low.is_finite() && high.is_finite()).then_some((low, high))
    }
}

/// Earlier weighings that bear on this board. Read it before recording the board.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ledger {
    /// The same runs, weighed before.
    pub same_runs: Option<Weighed>,
    /// Other sets of runs with this exact recipe. Newest first, at most three.
    pub same_recipe: Vec<Weighed>,
    /// Other recipes with the same method. Newest first, at most three.
    pub same_method: Vec<Weighed>,
}

impl Ledger {
    pub fn is_empty(&self) -> bool {
        self.same_runs.is_none() && self.same_recipe.is_empty() && self.same_method.is_empty()
    }
}

/// The recipe plus each run's identity (its seed and first samples).
///
/// The same runs opened twice have one key. Two folders that reuse a recipe and
/// seed names but hold different runs have different keys.
pub fn board_key(board: &Board) -> String {
    let mut runs: Vec<String> = board
        .series
        .iter()
        .map(crate::bench::run_fingerprint)
        .collect();
    runs.sort_unstable();
    format!(
        "{}
{}",
        fingerprint(board),
        runs.join(
            "
"
        )
    )
}

const HISTORY_KEY: &str = "weighing_history";

// The recent display can evict full measurements. Membership cannot expire.
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Seen {
    boards: BTreeSet<String>,
    runs: BTreeSet<String>,
}

impl Seen {
    fn load(
        memory: &Map<String, Value>,
        items: &[Weighed],
        hypotheses: &[Hypothesis],
    ) -> io::Result<Self> {
        let mut seen: Self = match memory.get(HISTORY_KEY) {
            Some(raw) => serde_json::from_value(raw.clone())
                .map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?,
            None => Self::default(),
        };
        if let Some(raw) = memory.get(HISTORY_KEY)
            && (raw["boards"].as_array().map(Vec::len) != Some(seen.boards.len())
                || raw["runs"].as_array().map(Vec::len) != Some(seen.runs.len()))
        {
            return Err(io::Error::new(ErrorKind::InvalidData, HISTORY_KEY));
        }
        // Older name-only rows cannot establish a fingerprint. Seed from
        // retained identities before the next display eviction, never counts.
        for item in items.iter().filter(|w| !w.ids.is_empty()) {
            seen.boards.insert(item.key());
            seen.runs.extend(item.ids.iter().cloned());
        }
        for h in hypotheses {
            seen.runs.extend(h.registered_runs.iter().cloned());
            for evaluation in &h.evaluations {
                if !evaluation.runs.is_empty() {
                    let mut ids = evaluation.runs.clone();
                    ids.sort_unstable();
                    if evaluation.board.ends_with(&format!("\n{}", ids.join("\n"))) {
                        seen.boards.insert(evaluation.board.clone());
                    }
                    seen.runs.extend(evaluation.runs.iter().cloned());
                }
            }
        }
        if seen.runs.contains("") || seen.boards.contains("") {
            return Err(io::Error::new(ErrorKind::InvalidData, HISTORY_KEY));
        }
        Ok(seen)
    }

    fn stage(&mut self, memory: &mut Map<String, Value>, weighed: &Weighed) -> io::Result<bool> {
        self.runs.extend(weighed.ids.iter().cloned());
        let first = !weighed.ids.is_empty() && self.boards.insert(weighed.key());
        memory.insert(HISTORY_KEY.into(), serde_json::to_value(self)?);
        Ok(first)
    }
}

pub fn known_runs(directory: &Path) -> Vec<String> {
    let memory = workbench::read_memory(&directory.join(MEMORY_FILE));
    let Ok(state) = BenchState::from_memory(&memory) else {
        return Vec::new();
    };
    Seen::load(&memory, &ledger_from(&memory), &state.hypotheses)
        .map(|s| s.runs.into_iter().collect())
        .unwrap_or_default()
}

/// The board as weighed today.
pub fn weighed_now(board: &Board, date: &str) -> Weighed {
    let weighing = weigh(board);
    let reading = read_board(board);
    let runs = weighing
        .neighborhoods
        .iter()
        .map(|near| RunMark {
            name: near.name.clone(),
            low: near.low,
            at: near.at,
            median: near.median,
            q1: near.q1,
            q3: near.q3,
            last: reading
                .series
                .iter()
                .find(|series| series.name == near.name)
                .and_then(|series| series.last.as_ref())
                .map(|mark| mark.loss),
        })
        .collect();
    Weighed {
        date: date.to_string(),
        fingerprint: fingerprint(board),
        runs,
        abstain: weighing.abstain,
        ids: board
            .series
            .iter()
            .map(crate::bench::run_fingerprint)
            .collect(),
    }
}

/// What the ledger already holds about this board.
pub fn ledger_for(directory: &Path, board: &Board) -> Ledger {
    display(&read_ledger(directory), &weighed_now(board, ""))
}

fn display(items: &[Weighed], now: &Weighed) -> Ledger {
    let key = now.key();
    let method = now.method();
    let mut ledger = Ledger::default();
    for item in items {
        if item.key() == key {
            ledger.same_runs.get_or_insert_with(|| item.clone());
        } else if item.fingerprint == now.fingerprint {
            if ledger.same_recipe.len() < SHOWN {
                ledger.same_recipe.push(item.clone());
            }
        } else if method.is_some() && item.method() == method && ledger.same_method.len() < SHOWN {
            ledger.same_method.push(item.clone());
        }
    }
    ledger
}

/// Keep this weighing. The same runs with the same numbers keep their first date.
pub fn record_weighing(directory: &Path, weighed: &Weighed) -> Result<(), std::io::Error> {
    if weighed.runs.is_empty() {
        return Ok(());
    }
    workbench::update_memory(&directory.join(MEMORY_FILE), |memory| {
        let mut items = checked_ledger(memory)?;
        let mut seen = Seen::load(memory, &items, &[])?;
        seen.stage(memory, weighed)?;
        stage_display(memory, &mut items, weighed);
        Ok(true)
    })
}

fn checked_ledger(memory: &Map<String, Value>) -> io::Result<Vec<Weighed>> {
    let items = ledger_from(memory);
    if memory
        .get(KEY)
        .is_some_and(|v| v.as_array().is_none_or(|a| a.len() != items.len()))
    {
        return Err(io::Error::new(ErrorKind::InvalidData, KEY));
    }
    Ok(items)
}

fn stage_display(memory: &mut Map<String, Value>, items: &mut Vec<Weighed>, weighed: &Weighed) {
    if weighed.runs.is_empty() {
        return;
    }
    let key = weighed.key();
    if items
        .iter()
        .any(|item| item.key() == key && item.same_numbers(weighed))
    {
        return;
    }
    items.retain(|item| item.key() != key);
    items.insert(0, weighed.clone());
    items.truncate(KEEP);
    memory.insert(
        KEY.into(),
        Value::Array(items.iter().map(to_value).collect()),
    );
}

/// Returned only after the new state has replaced the previous file.
pub struct BoardVisit {
    pub ledger: Ledger,
    pub state: BenchState,
    pub checkpoint: Option<u32>,
}

/// Retest and count a board against a single locked snapshot. The display
/// describes previous measurements, even though the new one is saved now.
pub fn visit_board(directory: &Path, board: &Board, date: &str) -> io::Result<BoardVisit> {
    let weighed = weighed_now(board, date);
    let mut visit = None;
    workbench::update_memory(&directory.join(MEMORY_FILE), |memory| {
        let mut state = BenchState::from_memory(memory)?;
        let mut items = checked_ledger(memory)?;
        let ledger = display(&items, &weighed);
        let mut seen = Seen::load(memory, &items, &state.hypotheses)?;
        let first = seen.stage(memory, &weighed)?;

        let method = crate::bench::board_method(board);
        let batch: Vec<_> = state
            .hypotheses
            .iter()
            .filter(|h| h.method == method)
            .cloned()
            .collect();
        if !batch.is_empty() {
            let results = crate::bench::test_all(board, &batch, &state.tools, date);
            for (h, evaluation) in state
                .hypotheses
                .iter_mut()
                .filter(|h| h.method == method)
                .zip(results)
            {
                workbench::record(h, evaluation);
            }
        }
        let checkpoint = state.stage_open(memory, first, date)?;
        stage_display(memory, &mut items, &weighed);
        visit = Some(BoardVisit {
            ledger,
            state,
            checkpoint,
        });
        Ok(true)
    })?;
    Ok(visit.expect("the transaction staged a visit"))
}

/// Session proposals refer to the tools and hypothesis IDs at session start.
/// Reject stale proposals instead of overwriting another window's retests.
pub fn save_session(
    directory: &Path,
    board: &Board,
    session: &Workbench,
    tools: &[LearnedTool],
    hypotheses: &[Hypothesis],
) -> io::Result<()> {
    workbench::update_memory(&directory.join(MEMORY_FILE), |memory| {
        let mut state = BenchState::from_memory(memory)?;
        if state.tools != tools || state.hypotheses != hypotheses {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "workbench changed during session",
            ));
        }
        let seen = Seen::load(memory, &checked_ledger(memory)?, &state.hypotheses)?;
        state.tools.splice(0..0, session.learned.iter().cloned());
        for name in &session.used {
            crate::bench::note_use(&mut state.tools, name, board);
        }
        let mut proposed = session.proposed.clone();
        for h in &mut proposed {
            for id in &seen.runs {
                if !h.registered_runs.contains(id) {
                    h.registered_runs.push(id.clone());
                }
            }
        }
        state.hypotheses.splice(0..0, proposed);
        state.stage_session(memory)?;
        Ok(true)
    })
}

fn read_ledger(directory: &Path) -> Vec<Weighed> {
    ledger_from(&workbench::read_memory(&directory.join(MEMORY_FILE)))
}

fn ledger_from(memory: &Map<String, Value>) -> Vec<Weighed> {
    memory
        .get(KEY)
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(from_value).collect())
        .unwrap_or_default()
}

fn recipe_field(fingerprint: &str, field: &str) -> Option<Value> {
    serde_json::from_str::<Value>(fingerprint)
        .ok()
        .and_then(|value| value.get(field).cloned())
}

fn number(value: f64) -> Value {
    serde_json::Number::from_f64(value)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

fn to_value(item: &Weighed) -> Value {
    let runs = item
        .runs
        .iter()
        .map(|run| {
            let mut object = Map::new();
            object.insert("name".into(), Value::String(run.name.clone()));
            object.insert("low".into(), number(run.low));
            object.insert("at".into(), number(run.at));
            object.insert("median".into(), number(run.median));
            object.insert("q1".into(), number(run.q1));
            object.insert("q3".into(), number(run.q3));
            object.insert("last".into(), run.last.map(number).unwrap_or(Value::Null));
            Value::Object(object)
        })
        .collect();
    let mut object = Map::new();
    object.insert("date".into(), Value::String(item.date.clone()));
    object.insert(
        "fingerprint".into(),
        Value::String(item.fingerprint.clone()),
    );
    object.insert("abstain".into(), Value::Bool(item.abstain));
    object.insert("runs".into(), Value::Array(runs));
    object.insert(
        "ids".into(),
        Value::Array(item.ids.iter().cloned().map(Value::String).collect()),
    );
    Value::Object(object)
}

fn from_value(value: &Value) -> Option<Weighed> {
    let object = value.as_object()?;
    let runs = object
        .get("runs")?
        .as_array()?
        .iter()
        .map(|run| {
            let run = run.as_object()?;
            if run
                .get("last")
                .is_some_and(|v| !v.is_null() && !v.is_number())
            {
                return None;
            }
            let field = |name: &str| run.get(name).and_then(Value::as_f64);
            Some(RunMark {
                name: run.get("name")?.as_str()?.to_string(),
                low: field("low")?,
                at: field("at")?,
                median: field("median")?,
                q1: field("q1")?,
                q3: field("q3")?,
                last: field("last"),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Weighed {
        date: object.get("date")?.as_str()?.to_string(),
        fingerprint: object.get("fingerprint")?.as_str()?.to_string(),
        runs,
        abstain: object.get("abstain")?.as_bool()?,
        ids: match object.get("ids") {
            None => Vec::new(),
            Some(value) => value
                .as_array()?
                .iter()
                .map(|id| id.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()?,
        },
    })
}
