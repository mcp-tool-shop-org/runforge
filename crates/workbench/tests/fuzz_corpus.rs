//! Deterministic seed-corpus regression tests matching the `wording_fence` and `formula_expr`
//! fuzz targets in `fuzz/fuzz_targets/`.
//!
//! Runs on every platform in CI via `cargo test --locked --workspace`.

use std::sync::Arc;

use serde_json::{Map, Value, json};
use workbench::{
    Board, Host, Measure, NOTE_LIMIT, Run, Workbench, canonical, direction_of, parse, parse_open,
    reason_allowed, split_knobs, wording_problem, wording_problem_naming,
};

const MEASURES: &[Measure] = &[
    Measure {
        name: "low",
        args: "",
        means: "lowest loss",
    },
    Measure {
        name: "p50",
        args: "",
        means: "median latency",
    },
    Measure {
        name: "p99",
        args: "",
        means: "tail latency",
    },
];

struct SeedHost;

impl Host for SeedHost {
    fn program(&self) -> &str {
        "SeedHost"
    }
    fn subject(&self) -> &str {
        "seed runs"
    }
    fn build_example(&self) -> &str {
        "For example, p99 / p50."
    }
    fn measures(&self) -> &[Measure] {
        MEASURES
    }
    fn measure(&self, run: usize, name: &str, _args: &[f64]) -> Result<f64, String> {
        let base = 1.0 + run as f64;
        match name {
            "low" => Ok(base),
            "p50" => Ok(base * 10.0),
            "p99" => Ok(base * 20.0),
            _ => Err("unknown measure".to_string()),
        }
    }
}

fn seed_board() -> Board {
    let runs: Vec<Run> = [4, 4, 16, 16]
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
        key: "seed".to_string(),
        method: "sft".to_string(),
        host: Arc::new(SeedHost),
    }
}

#[test]
fn wording_fence_seed_corpus_never_panics() {
    let clean = "Higher rank may reduce tail drift across runs.";
    assert!(wording_problem(clean, NOTE_LIMIT).is_none());
    assert!(reason_allowed(clean));
    assert!(
        wording_problem_naming("Watch p99 against p50.", NOTE_LIMIT, &["p50", "p99"]).is_none()
    );

    let rejected_plain = [
        "Loss dropped by 5 percent.",
        "**Bold** markdown is rejected.",
        "# Heading markdown is rejected.",
        "This proves the knob is best.",
        "We recommend this winner and always should pick it.",
    ];
    for text in rejected_plain {
        assert!(wording_problem(text, NOTE_LIMIT).is_some());
    }
    assert!(wording_problem("", NOTE_LIMIT).is_none());

    let long_note = "word ".repeat(200);
    assert!(wording_problem(&long_note, NOTE_LIMIT).is_some());

    let rejected_named = ["p99x drifted", "the 99th percentile", "p 99 moved"];
    for text in rejected_named {
        assert!(wording_problem_naming(text, NOTE_LIMIT, &["p50", "p99"]).is_some());
    }

    assert!(direction_of("raise", "down").is_some());
    assert!(direction_of("lower", "up").is_some());
    assert!(direction_of("sideways", "down").is_none());
    assert!(direction_of("raise", "flat").is_none());
}

#[test]
fn formula_expansion_seed_corpus_never_panics() {
    let parsed = parse("p99 / p50", MEASURES).expect("host formula should parse");
    assert_eq!(canonical(&parsed), "(p99 / p50)");

    let expanded = parse_open("tail_ratio + 1", MEASURES, &|name| {
        (name == "tail_ratio").then(|| "p99 / p50".to_string())
    })
    .expect("learned tool should expand");
    assert_eq!(canonical(&expanded), "((p99 / p50) + 1)");

    let deep_cycle = parse_open("loop_a", MEASURES, &|name| {
        (name == "loop_a").then(|| "loop_a + 1".to_string())
    });
    assert!(deep_cycle.is_err());

    let host = SeedHost;
    assert!(host.measure(0, "low", &[]).is_ok());
    assert!(host.measure(0, "p50", &[]).is_ok());
    assert!(host.measure(0, "p99", &[]).is_ok());
    assert!(host.measure(0, "unknown", &[]).is_err());
}

#[test]
fn workbench_tool_dispatch_seed_corpus_never_panics() {
    let mut bench = Workbench::new(seed_board(), Vec::new(), Vec::new(), "2026-12-07");
    let payloads = [
        ("measure", json!({"formula": "p99 / p50"})),
        ("measure", json!({"formula": "bad + ("})),
        ("measure", json!({})),
        ("compare_knob", json!({"knob": "lora_r", "formula": "low"})),
        ("compare_knob", json!({"knob": 123})),
        (
            "learn_tool",
            json!({"name": "tail_gap", "formula": "p99 - p50", "meaning": "Gap between tail and median."}),
        ),
        ("learn_tool", json!({"name": "BAD NAME", "formula": "low"})),
        (
            "propose_hypothesis",
            json!({
                "knob": "lora_r",
                "formula": "low",
                "knob_change": "raise",
                "formula_moves": "down",
                "why": "Higher rank may reduce floor loss."
            }),
        ),
        ("propose_hypothesis", json!({"knob": "lora_r", "why": "99"})),
        ("unknown_tool", json!({"anything": [1, 2, 3]})),
        ("finish", json!({"note": "Looked at rank against loss."})),
        ("measure", json!({"formula": "low"})),
    ];
    for (tool, args) in payloads {
        let reply = bench.call(tool, &args);
        assert!(!reply.is_empty());
    }
    assert!(bench.finished);
}
