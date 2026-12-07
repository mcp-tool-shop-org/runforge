//! Deterministic seed-corpus regression tests matching the `fuzz/fuzz_targets/` entrypoints.
//!
//! Runs on every platform in CI via `cargo test --locked --workspace`.

use runforge_core::{
    Board, Sample, Series, canonical, curve_csv, entry_json, evaluate, hyperparameter_diffs,
    is_heading, list_csv, load_bytes, normalize_recipe, orientation_allowed, parse_formula,
    recipe_keys,
};
use serde_json::{Map, Value, json};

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

#[test]
fn history_json_seed_corpus_never_panics() {
    let invalid_seeds: &[&[u8]] = &[
        b"",
        b"\xff\xfe\x00",
        b"{}",
        b"null",
        b"[] []",
        b"[{\"run_id\":\"a\",\"run_id\":\"b\"}]",
        b"[{\"run_id\":\"a\",\"hyperparameters\":{\"lr\":1,\"lr\":2}}]",
        b"[{\"run_id\":\"unclosed",
    ];
    for seed in invalid_seeds {
        assert!(load_bytes(seed).is_err());
    }

    let valid_seeds: &[&[u8]] = &[
        b"[]",
        br#"[{"run_id":"r1","status":"completed","started_at":"2026-10-01T00:00:00Z","final_loss":0.25,"loss_history":[1.0,null,0.25],"hyperparameters":{"lr":0.001,"rank":8}},{"run_id":"r2","status":"failed","started_at":"bad-time","final_loss":null,"loss_history":[],"hyperparameters":{"lr":0.002,"rank":8},"extra_field":{"nested":true}},{"missing_id":true}]"#,
        br#"[{"run_id":"dup","schema_version":"2.0","loss_history":[0.5,true,"gap"]},{"run_id":"dup","loss_history":[0.4]}]"#,
    ];
    for seed in valid_seeds {
        let history = load_bytes(seed).expect("valid seed should parse");
        let _ = history.display_order();
        let _ = history.best_loss_index();
        let _ = list_csv(&history);
        for entry in &history.entries {
            let _ = curve_csv(entry);
            let _ = entry_json(entry);
        }
        if history.entries.len() >= 2 {
            let _ = hyperparameter_diffs(
                &history.entries[0].hyperparameters,
                &history.entries[1].hyperparameters,
            );
        }
    }
}

#[test]
fn recipe_normalization_seed_corpus_never_panics() {
    let recipes = [
        json!({}),
        json!({"lr": 1e-4, "schedule": "cosine", "lora": {"r": 16, "alpha": 32, "dropout": 0.05}}),
        json!({"lora_r": 8, "lora": {"r": 16, "custom": 1}, "per_device_train_batch_size": 4, "gradient_accumulation_steps": 2, "z_extra": "kept"}),
    ];
    for value in recipes {
        let Value::Object(map) = value else {
            unreachable!();
        };
        let normalized = normalize_recipe(map);
        let keys = recipe_keys(&normalized);
        assert_eq!(keys.len(), normalized.len());
    }
}

#[test]
fn formula_expr_seed_corpus_never_panics() {
    let board = fixture_board();

    let valid_formulas = [
        "last / low",
        "knob('lora_r')",
        "abs(last - low) + sqrt(min(first, low, last))",
        "ln(exp(1.0)) + max(low, last)",
        "-(low ^ 2)",
    ];
    for formula in valid_formulas {
        let expr = parse_formula(formula).expect("valid formula seed should parse");
        let formatted = canonical(&expr);
        assert!(parse_formula(&formatted).is_ok());
        assert!(evaluate(&board, formula, &[]).is_ok());
    }

    let non_finite_or_missing = [
        "1 / 0",
        "sqrt(-1)",
        "ln(0)",
        "exp(1000)",
        "knob('missing_knob')",
    ];
    for formula in non_finite_or_missing {
        assert!(parse_formula(formula).is_ok());
        let column = evaluate(&board, formula, &[]).expect("valid syntax should return a column");
        assert!(column.finite().is_empty());
        assert!(column.values.iter().all(|(_, value)| value.is_err()));
    }

    let too_long = "1 + ".repeat(70) + "1";
    let too_many_parts = "1 + ".repeat(40) + "1";
    let too_deep = "(".repeat(20) + "low" + &")".repeat(20);
    let invalid_formulas = [
        "",
        "   ",
        too_long.as_str(),
        too_many_parts.as_str(),
        too_deep.as_str(),
        "knob('unclosed",
        "knob('bad-char')",
        "knob(low)",
        "unknown_measure",
        "abs(1, 2)",
        "low last",
        "1 + @",
        "(low",
    ];
    for formula in invalid_formulas {
        assert!(parse_formula(formula).is_err());
        assert!(evaluate(&board, formula, &[]).is_err());
    }
}

#[test]
fn orientation_and_heading_seed_corpus_never_panics() {
    assert!(orientation_allowed(
        "The curves dip early and remain noisy through the later epochs."
    ));
    assert!(!orientation_allowed("Seed 42 won with loss 0.5."));
    assert!(!orientation_allowed("**Bold** markdown is rejected."));
    assert!(!orientation_allowed("# Heading line"));
    assert!(!orientation_allowed(
        "Raise the learning rate on the next run."
    ));
    assert!(is_heading("In short"));
    assert!(!is_heading("Plain prose sentence."));
}
