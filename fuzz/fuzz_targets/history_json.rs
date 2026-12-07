#![no_main]

use libfuzzer_sys::fuzz_target;
use runforge_core::{
    curve_csv, entry_json, hyperparameter_diffs, list_csv, load_bytes, normalize_recipe,
    recipe_keys,
};
use serde_json::Value;

fuzz_target!(|data: &[u8]| {
    if let Ok(history) = load_bytes(data) {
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

    if let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(data) {
        let normalized = normalize_recipe(map);
        let _ = recipe_keys(&normalized);
    }
});
