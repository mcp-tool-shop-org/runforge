# runforge: how it works

Mapped at 2026-12-07 from commit 140f587 by Atlas 1.28.0.

## What this is

A Windows instrument for fine-tuning runs: it draws every stored sample from a folder of run records, writes a report, and gives a local model a workbench. A Rust core library and a workbench crate shared with ScalarScope, with an egui desktop app on top. (written by a person)

12 parts, mostly Rust (40 files), CSS (2), PowerShell (2), TypeScript (2), Astro (1) and JavaScript (1). Work enters through 7 doors; CI, formula_expr, history_json, runforge and wording_fence each reach 3 parts, and CI is followed because a pull request goes through it. It deploys a site to GitHub Pages. formula_expr, history_json, runforge and wording_fence are commands built from crates/runforge and fuzz (nothing ships them).

## What changed since 2026-12-05 (8b6dfb7)

- fuzz now imports runforge-core.
- fuzz now imports workbench.
- CI's pull request trigger now also names `.cargo/**` and `osv-scanner.toml`.
- CI's push trigger now also names `.cargo/**` and `osv-scanner.toml`.
- OpenSSF Scorecard (.github/workflows/scorecard.yml) is a new door. It starts on a `branch_protection_rule` event; on a schedule (`29 17 * * 2`), Tuesday at 17:29 UTC; or by hand. It runs no file this map can see.
- And 3 more changes to doors.
- crates/runforge-core/ is now also read by fuzz/Cargo.toml.
- crates/workbench/ is now also read by fuzz/Cargo.toml.
- fuzz/fuzz_targets/formula_expr.rs is now read by fuzz/Cargo.toml.
- And 2 more new writers and readers of places.
- fuzz is a new part, drawn from `fuzz/**`.
- 11 files added and 10 changed content, across 7 parts.

## What comes in

1. **CI.** On a pull request touching 8 paths; on a push to main touching 8 paths; or by hand. Runs crates/runforge-core/src/expr.rs, crates/runforge-core/src/parse.rs, crates/runforge-core/src/report.rs and 20 more; checks crates/runforge-core/src/lib.rs and crates/workbench/src/lib.rs.
2. **Deploy site to GitHub Pages.** On a push to main touching 2 paths; or by hand. Runs site/astro.config.mjs and site/src/.
3. **OpenSSF Scorecard.** On a `branch_protection_rule` event; on a schedule (`29 17 * * 2`), Tuesday at 17:29 UTC; or by hand. Runs no file this map can see.
4. **formula_expr** (a command built from fuzz, which nothing ships). Runs fuzz/fuzz_targets/formula_expr.rs.
5. **history_json** (a command built from fuzz, which nothing ships). Runs fuzz/fuzz_targets/history_json.rs.
6. **runforge** (a command built from crates/runforge, which nothing ships). Runs crates/runforge/src/main.rs.
7. **wording_fence** (a command built from fuzz, which nothing ships). Runs fuzz/fuzz_targets/wording_fence.rs.

## What happens through CI

1. The workflow runs 6 files in runforge, 11 files in runforge-core, and 6 files in workbench; it checks crates/runforge-core/src/lib.rs in runforge-core and crates/workbench/src/lib.rs in workbench.
2. It uploads coverage to Codecov.

## Who reads the results

CI writes nothing this map can see.

## The other doors

**Deploy site to GitHub Pages** runs site/astro.config.mjs and site/src/, and deploys the site.

**OpenSSF Scorecard** runs no file this map can see and uploads a SARIF report to code scanning.

**formula_expr** (a command built from fuzz, which nothing ships) runs fuzz/fuzz_targets/formula_expr.rs and reaches runforge-core and workbench.

**history_json** (a command built from fuzz, which nothing ships) runs fuzz/fuzz_targets/history_json.rs and reaches runforge-core and workbench.

**runforge** (a command built from crates/runforge, which nothing ships) runs crates/runforge/src/main.rs and reaches runforge-core and workbench.

**wording_fence** (a command built from fuzz, which nothing ships) runs fuzz/fuzz_targets/wording_fence.rs and reaches runforge-core and workbench.

## What breaks what

- **runforge-core** is imported by 2 parts (fuzz, runforge) and sits on the path of 5 doors.
- **workbench** is imported by 2 parts (fuzz, runforge-core) and sits on the path of 5 doors.
- **fuzz** is imported by no other part and sits on the path of 3 doors.
- **runforge** is imported by no other part and sits on the path of 2 doors.

scripts holds only PowerShell files, which this map does not read, so what uses it cannot be seen.

## What tends to change together

- **crates/runforge-core/src/bench.rs** and **crates/runforge-core/tests/bench.rs** changed together in 6 of 7 commits, inside the runforge-core part.
- **crates/runforge-core/src/lib.rs** and **crates/runforge-core/src/report.rs** changed together in 6 of 10 commits, inside the runforge-core part.
- **crates/runforge-core/src/ledger.rs** and **crates/runforge-core/tests/bench.rs** changed together in 4 of 7 commits, inside the runforge-core part.
- **crates/runforge-core/src/lib.rs** and **crates/runforge-core/src/session.rs** changed together in 6 of 12 commits, inside the runforge-core part.
- **crates/runforge-core/src/lib.rs** and **crates/runforge/src/instrument.rs** changed together in 6 of 12 commits, and the runforge part imports the runforge-core part.

Confidence is low: fewer than 25 source files reach 10 revisions in the window.

Window: 180 days; a pair counts from 3 shared commits, since 2 source files reach 10 revisions; the floor rises to 10 when 25 do.

## What no test touches

- **fuzz** is imported by no test.

runforge is tested only by the unit tests in its own files.

scripts holds only PowerShell files, which this map does not read, so whether a test touches it cannot be seen.

## Written but never read

No place this map can see is written, so none goes unread.

## Helpers that look duplicated

These are candidates from names and call order, not a judgement.

- **compare_knob** is exported by crates/runforge-core/src/bench.rs (runforge-core) and crates/workbench/src/bench.rs (workbench); the two look alike.
- **evaluate** is exported by crates/runforge-core/src/bench.rs (runforge-core) and crates/workbench/src/bench.rs (workbench); the two look alike.
- **experiment_for** is exported by crates/runforge-core/src/bench.rs (runforge-core) and crates/workbench/src/bench.rs (workbench); the two look alike.
- **learn_tool** is exported by crates/runforge-core/src/bench.rs (runforge-core) and crates/workbench/src/bench.rs (workbench); the two look alike.
- **note_use** is exported by crates/runforge-core/src/bench.rs (runforge-core) and crates/workbench/src/bench.rs (workbench); the two look alike.

And 10 more pairs.

## Generated, never hand-edited

Nothing in this repository writes to a tracked place this map can see.

## Hand-authored

People write .cargo/, .github/, docs/, the repository root and site/. The data in packaging/ and samples/ is written by no code this map names; 3 writes with paths built at run time may land here.

## Where to start

fuzz/fuzz_targets/formula_expr.rs → crates/runforge-core/src/lib.rs → crates/workbench/src/lib.rs → crates/workbench/src/bench.rs → crates/workbench/src/board.rs → crates/workbench/src/testing.rs → crates/workbench/src/expr.rs

Read those in order to follow one run of formula_expr end to end. This path follows formula_expr (a command built from fuzz, which nothing ships) from its entry, since CI runs only tests, scripts that import no code here and checks.

## What this map cannot see

- 3 writes and 1 read use paths built at run time and are not named here.
- 5 writes and 6 reads go to a path their caller passes, not to this repository.
- Statistics confidence is low: fewer than 25 source files reach 10 revisions in the window.

Regenerate with `npx --yes @dogfood-lab/atlas map`.
