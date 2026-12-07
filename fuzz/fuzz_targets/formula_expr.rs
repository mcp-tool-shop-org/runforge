#![no_main]

use libfuzzer_sys::fuzz_target;
use runforge_core::{
    Board, LOSS_MEASURES, Sample, Series, canonical, evaluate, parse_formula, read_board,
};
use serde_json::{Map, Value};

fn fixture_board() -> Board {
    let mut recipe = Map::new();
    recipe.insert("lora_r".to_string(), Value::from(16));
    recipe.insert("learning_rate".to_string(), Value::from(1e-4));
    let series = Series {
        name: "seed 42".to_string(),
        seed: Some(42),
        model: "fixture".to_string(),
        file_name: "run-config-seed42.json".to_string(),
        samples: vec![
            Sample {
                x: Some(0.0),
                loss: Some(2.0),
                lr: Some(1e-4),
                extra: Map::new(),
            },
            Sample {
                x: Some(1.0),
                loss: Some(0.5),
                lr: Some(5e-5),
                extra: Map::new(),
            },
            Sample {
                x: Some(2.0),
                loss: Some(0.7),
                lr: Some(1e-5),
                extra: Map::new(),
            },
        ],
        recipe: recipe.clone(),
        summary: Map::new(),
    };
    Board {
        series: vec![series],
        skipped: 0,
        shared: recipe,
        varying: Vec::new(),
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };

    if let Ok(expr) = parse_formula(text) {
        let formatted = canonical(&expr);
        let _ = parse_formula(&formatted);
    }

    let _ = workbench::parse_open(text, LOSS_MEASURES, &|name| {
        if name == "rebound" {
            Some("last / low".to_string())
        } else {
            None
        }
    });

    let board = fixture_board();
    let _ = read_board(&board);
    let _ = evaluate(&board, text, &[]);
});
