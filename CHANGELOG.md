# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

- OpenSSF supply-chain and dependency hardening:
  - Disabled Linux-only default features on `eframe` (keeping `accesskit`, `default_fonts`, `links`, and `wgpu`) and `rfd`, removing `ttf-parser` (`RUSTSEC-2026-0192`), `sctk-adwaita`, `tiny-skia`, and `ashpd` from `Cargo.lock`, and pruned the corresponding stale license exceptions from `deny.toml`.
  - Updated `Cargo.lock`: `rustix` 1.1.5 -> 1.1.6 (`RUSTSEC-2026-0486`), `tokio` 1.53.2 -> 1.54.1 (`RUSTSEC-2026-0386`), plus yanked crates `async-executor` 1.14.0 -> 1.14.1, `clipboard-win` 5.4.1 -> 5.5.0, and `pin-project-lite` 0.2.17 -> 0.2.19.
  - Added `osv-scanner.toml` and updated `.cargo/audit.toml` to scope the three Linux-only unmaintained `accesskit_unix` / `zbus 5` notices (`RUSTSEC-2026-0370`, `RUSTSEC-2026-0371`, `RUSTSEC-2026-0372`) that are never compiled on Windows while keeping Windows UI Automation (`eframe/accesskit`) active.
  - Hardened `.github/workflows/ci.yml` and `.github/workflows/pages.yml` with top-level `permissions: {}`, minimal job-level permissions, `persist-credentials: false`, and full 40-char commit SHA pins on all GitHub Actions; added `.github/dependabot.yml` with `open-pull-requests-limit: 0` (security-updates-only) for `github-actions`, `cargo`, and `/site` `npm`.
  - Added standalone `fuzz/` (`cargo-fuzz` / `libfuzzer-sys`) targets (`history_json`, `formula_expr`, `wording_fence`) and deterministic CI seed-corpus tests in `crates/runforge-core/tests/fuzz_corpus.rs` and `crates/workbench/tests/fuzz_corpus.rs`.
  - Added the OpenSSF Scorecard badge to `README.md`.

- Dependency lockfile bump (`Cargo.lock`): `url` 2.5.8 -> 2.5.9 (with `form_urlencoded` 1.2.2 -> 1.2.3) for RUSTSEC-2026-0592.

Workbench wording fixes, found in ScalarScope's live sessions:
- A recorded hypothesis read "On these runs it is passes its test on these runs alone". Each state now has its own sentence, such as "It passes its test on these runs alone." RunForge's sidecar shows these sentences too, so this is a bug fix to RunForge's wording.
- The tool schema's description of the closing note now asks the model to use the program's words when it reports a state. A model had called a hypothesis "supported" when it had only passed on one set of runs. RunForge's schema snapshot changes in exactly that line.
- A run plan now names the two settings the comparison used, the lowest and the highest. Before, it named the first two in file order.

A workbench host can word how the tool schema asks for a hypothesis's reason and for the closing note. RunForge keeps its wording: a test holds its tool schema byte for byte to the snapshot taken before the change. Each step of a session now records the chat round it came in, so a record shows which calls were written before the model read any of their answers.

The workbench's wording fence lets a host's measure and learned-tool names through when they carry digits, as ScalarScope's `p50` and `p99` do. Only an exact whole name passes: `99th`, `p99x` and `p 99` are still refused. When a host has such names, a digit refusal says which ones may be written. RunForge's measures have no digits, so its fence reads exactly as before.

The workbench moved into a crate of its own, `crates/workbench`, so ScalarScope can share it. The formula language, the hypotheses and their evidence, the session and the local-model loop live there behind a small interface: a host hands over its runs with their knobs and names and computes its own measures. RunForge's loss measures, its recipes and its memory file stay in `runforge-core`, and the window behaves as before. The loop now reads Ollama's digest for the model it chose, and the status line shows it beside the model's name. Every RunForge test moved with the code it tests and still passes.

The README, the landing page, and the handbook describe the instrument, the report and the workbench; the handbook gains a workbench page and a reference of hypothesis states, verdicts and limits. Coverage is 93.8% of lines, with each pull request's new lines also held to 90%. No package has been submitted to Partner Center.

The workbench sits under Ask in the sidecar, so a session's calls, the formula box and the model's note appear where you pressed the button; learned tools fold away under a count. Paths in the window show your home folder as `~`, and opening a series folder clears an old status line. A run plan reads "a second value of your choice", and a tool used once says so.

Live sessions while taking Store screenshots shaped the loop: finish is offered only after a look and a build, a model that answers in prose is reminded once to use the tools, and at most three calls run per round so a model cannot spend its whole budget listing measures. Recipe chips move to a new row instead of being clipped, and the low-row charts fit their cards.

`samples/` holds two folders of real fine-tuning runs to open, also as one zip, with the training-data block removed; a test keeps them loading.

The Store package keeps the 1.0.x Application Id, `App`, so an update from the classifier keeps the user's Start and taskbar pins. The pack script refuses a manifest with any other Id.

A formula's limits count what a reader sees: 64 parts (numbers, names, calls, operators) and 16 levels of parentheses, calls and signs. Before, they counted parser steps, so a formula with five functions was refused.

The window is an instrument. A folder of run-config series draws every sample, the shared recipe, and a local sidecar. The row around the lows draws those samples on one linear scale, with a line through the lowest sample of each epoch. A spike above that row stays on the main chart. A backpropagate `run_history.json` still opens the history bench. The sidecar does not press Train and does not call a cloud model. It prints the weighing as one plain-text report, and Save report writes those same words. A local note may add one orientation paragraph only when that paragraph has no digit, no setting, and no verdict. The report weighs each low against the samples around it, cites the local reference cards it actually uses, and labels an assumption so it is not a result. Opening a folder does not replace a stored answer.

The report leads with its answer. "In short" says whether a run wins and why, then the runs, the argument, what changed and what did not, and what to do next, each part printed only when it has something to say. Each run's stretch around its deepest point now has a middle half (first to third quartile), so the report can say whether the gap between the runs' middles is smaller than the noise inside a single run, larger, or in between. No placeholder text is printed, and no interpretation the samples do not measure.

The memory file keeps the weighing as well as the notes: each run's deepest point, its middle and middle half, and its last sample, with the day it was first weighed. A later report sets the open runs beside earlier runs of the same recipe and other recipes with the same method, and names the settings where those recipes differ. The pane's list of earlier model notes is gone. Each reference card names the one kind of sentence it may back, and the report's source list prints that with the citation.

The sidecar is a workbench. Ask runs a session in which a local model that can call tools investigates the runs: it measures with formulas, compares a knob that changed, builds new formula tools, and proposes hypotheses about what a knob does. The program computes every result and writes every sentence with a number. A learned tool is a formula in a small language (no files, no network, no loops), kept only if it has a value on every run and is not a duplicate, and provisional until it is used on a second folder. A hypothesis fixes its knob, formula and direction when proposed; the program marks it not testable, confounded, inconclusive, supported or refuted, using an exact rank test and Holm's adjustment, and plans the smallest set of runs that would settle it. Opening a folder retests the stored hypotheses for its method. The pane has a formula box, the last session's calls and the learned tools; the report lists the hypotheses and the learned tools. Recipes that nest LoRA settings under `lora` or use `lr` and `schedule` are read as the usual knobs, and two runs with one seed are named apart by file. The design and its sources are in `docs/sidecar-workbench.md`.

Evidence for a hypothesis now gathers across folders. Each folder gives a permutation e-value, with λ from a table of group sizes fixed in advance, multiplied across folders whose runs are new; a folder holding any run RunForge knew when the hypothesis was registered does not count, and a run already counted is not counted again. Verdicts are issued only at checkpoints, one every five new folders, by e-BH at a 5% false discovery rate over both directions of every hypothesis, so supported and refuted are both error-controlled. An outside review (Kimi K3, by hand) checked the method; its four fixes are in, recorded in `docs/evidence.consult.response.md`. The report prints each hypothesis's latest checkpoint verdict, its evidence so far for and against, and how many folders counted; a folder's own test is labeled "on these runs alone". Runs are identified by their seed and first samples, so two experiments that reuse a recipe and seed names are no longer mistaken for the same runs in the report's earlier weighings.

## [2.0.0]

The Windows bench reads a backpropagate `run_history.json`. It lists the runs, draws the stored loss, compares two rows, and exports the table. When `backprop` is already installed, Train, Eval, and Export model start that command, and Stop ends the process tree. The app does not contain the trainer.

Line coverage is gated at 90% in Codecov, for the project and for the patch.

The published Store app is still the 1.0.1 classifier build until a package above `1.0.1.0` is submitted on product `9PHL1HX0CGMF`.
