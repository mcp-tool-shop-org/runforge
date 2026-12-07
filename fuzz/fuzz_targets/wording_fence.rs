#![no_main]

use std::sync::Arc;

use libfuzzer_sys::fuzz_target;
use runforge_core::{is_heading, orientation_allowed};
use serde_json::{Map, Value};
use workbench::{
    Board, Host, Measure, NOTE_LIMIT, Run, Workbench, direction_of, reason_allowed, split_knobs,
    wording_problem, wording_problem_naming,
};

const MEASURES: &[Measure] = &[
    Measure {
        name: "low",
        args: "",
        means: "lowest loss",
    },
    Measure {
        name: "p99",
        args: "",
        means: "tail percentile",
    },
];

struct FuzzHost;

impl Host for FuzzHost {
    fn program(&self) -> &str {
        "Fuzz"
    }
    fn subject(&self) -> &str {
        "fuzz runs"
    }
    fn build_example(&self) -> &str {
        "For example, p99 / low."
    }
    fn measures(&self) -> &[Measure] {
        MEASURES
    }
    fn measure(&self, run: usize, name: &str, _args: &[f64]) -> Result<f64, String> {
        let base = 1.0 + run as f64;
        match name {
            "low" => Ok(base),
            "p99" => Ok(base * 2.0),
            _ => Err("unknown measure".to_string()),
        }
    }
}

fn fixture_board() -> Board {
    let runs: Vec<Run> = [4, 16]
        .iter()
        .enumerate()
        .map(|(index, rank)| Run {
            name: format!("run {index}"),
            seed: Some(index as i64),
            knobs: [("lora_r".to_string(), Value::from(*rank))]
                .into_iter()
                .collect::<Map<_, _>>(),
            identity: format!("id{index}"),
        })
        .collect();
    let (shared, varying) = split_knobs(&runs);
    Board {
        runs,
        shared,
        varying,
        key: "fuzz".to_string(),
        method: "sft".to_string(),
        host: Arc::new(FuzzHost),
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };

    let _ = wording_problem(text, NOTE_LIMIT);
    let _ = wording_problem_naming(text, NOTE_LIMIT, &["p50", "p99", "low"]);
    let _ = reason_allowed(text);
    let _ = orientation_allowed(text);
    let _ = is_heading(text);

    if let Some((left, right)) = text.split_once('\n') {
        let _ = direction_of(left, right);
    } else {
        let _ = direction_of(text, text);
    }

    if let Ok(value) = serde_json::from_str::<Value>(text) {
        let mut bench = Workbench::new(fixture_board(), Vec::new(), Vec::new(), "2026-12-07");
        for tool in [
            "measure",
            "compare_knob",
            "learn_tool",
            "propose_hypothesis",
            "finish",
            "unknown_tool",
        ] {
            let _ = bench.call(tool, &value);
        }
    }
});
