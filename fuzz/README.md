# RunForge fuzz targets (`cargo-fuzz`)

Standalone `libfuzzer-sys` fuzz targets exercising RunForge's untrusted-input boundaries in `runforge-core` and `workbench`:

- `history_json`: strict duplicate-key-rejecting `run_history.json` parser (`load_bytes`), display ordering, best-loss selection, hyperparameter diffing, CSV/JSON export, and `normalize_recipe` / `recipe_keys` on arbitrary JSON objects.
- `formula_expr`: workbench formula tokenizer, parser, size/depth/arity validator (`parse_formula`, `parse_open`), canonical formatting, and evaluation (`evaluate`) against a fixture board.
- `wording_fence`: model output wording fence (`wording_problem`, `wording_problem_naming`, `reason_allowed`, `orientation_allowed`, `is_heading`), hypothesis direction parsing (`direction_of`), and untrusted JSON tool-call dispatch (`Workbench::call`).

## Running

With `cargo-fuzz` and a nightly toolchain on Linux/macOS:

```bash
cargo +nightly fuzz run history_json -- -max_total_time=60
cargo +nightly fuzz run formula_expr -- -max_total_time=60
cargo +nightly fuzz run wording_fence -- -max_total_time=60
```

Deterministic seed-corpus tests covering the same entrypoints run on every platform in CI via `cargo test --locked --workspace` (`crates/runforge-core/tests/fuzz_corpus.rs` and `crates/workbench/tests/fuzz_corpus.rs`).
