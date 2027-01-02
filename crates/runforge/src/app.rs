//! The window. A history folder is the bench. A series folder is the instrument.
//!
//! Train, Eval, and Export model start an already-installed `backprop`. The trainer is not in
//! this package.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui::{self, Color32, RichText};
use egui_plot::{Line, Plot, PlotPoints, Points};
use runforge_core::{
    Board, Book, EvalSummary, History, HistoryError, HyperDiff, Hypothesis, LearnedTool, Ledger,
    LossSample, Prefs, Reading, RunEntry, Step, Theme, VERSION, Workbench, bench_board,
    comparison_report_full, curve_csv, curve_segments, earlier_readings, entry_json, evaluate,
    finite_points, format_f64, hyperparameter_diffs, known_runs, ledger_for, list_csv, load_folder,
    load_series_folder, read_board, read_book, read_hypotheses, read_prefs, read_tools, recall,
    remember, report_file_name, save_session, visit_board, write_prefs,
};

use crate::instrument::{
    InstrumentAction, InstrumentCache, SidecarView, draw_instrument, report_date, take_text_actions,
};
use crate::launch::{
    ALREADY_RUNNING, LaunchRequest, MISSING_TOOL, NEED_DATA, NO_CHECKPOINT, NOTHING_RUNNING,
    OPEN_FOLDER, SELECT_RUN, Session, ToolAnswer, apply_log_update, bust_tool_cache, eval_args,
    exit_note, export_args, start_installed, tool_answer, train_args,
};
use crate::sidecar::{BenchReply, start_bench};

struct Ink {
    note: Color32,
    failure: Color32,
    curve: Color32,
    curve_b: Color32,
}

/// Dark keeps the colors that already clear the dark fills. Light is a
/// separate pair: text at 4.5:1 on panel gray 248, lines at 3:1 on white.
fn ink(dark: bool) -> Ink {
    if dark {
        Ink {
            note: Color32::from_rgb(0xff, 0xd9, 0x3d),
            failure: Color32::from_rgb(0xff, 0x8a, 0x80),
            curve: Color32::from_rgb(0x4e, 0xcd, 0xc4),
            curve_b: Color32::from_rgb(0xff, 0x6b, 0x6b),
        }
    } else {
        Ink {
            note: Color32::from_rgb(0x6b, 0x44, 0x00),
            failure: Color32::from_rgb(0xa3, 0x20, 0x20),
            curve: Color32::from_rgb(0x0e, 0x6b, 0x66),
            curve_b: Color32::from_rgb(0xb4, 0x23, 0x18),
        }
    }
}

struct Row {
    file_index: usize,
    run_id: String,
    label: String,
}

type AskFolder = Box<dyn FnMut(&Prefs) -> Option<PathBuf>>;
type AskSave = Box<dyn FnMut(&str) -> Option<PathBuf>>;
type AskData = Box<dyn FnMut() -> Option<PathBuf>>;
type FindTool = Box<dyn FnMut() -> ToolAnswer>;
type StartCommand = Box<dyn FnMut(LaunchRequest) -> Result<Box<dyn Session>, &'static str>>;

enum Begin {
    Now(PathBuf, PathBuf),
    Later(PathBuf),
}

struct HeldLaunch {
    args: Vec<String>,
    cwd: PathBuf,
}

pub struct RunForgeApp {
    prefs_dir: PathBuf,
    prefs: Prefs,
    history: Option<History>,
    bench_rows: Vec<Row>,
    bench_notes: Vec<String>,
    series: Option<Board>,
    reading: Option<Reading>,
    instrument_cache: Option<InstrumentCache>,
    memory_line: String,
    earlier: Vec<String>,
    /// Earlier weighings that bear on the open series, read before it was recorded.
    ledger: Ledger,
    sidecar_status: String,
    sidecar_answer: String,
    /// A fresh orientation note crossed the fence. A recalled note does not set this.
    orientation_blocked: bool,
    ask: Option<Receiver<BenchReply>>,
    /// The learned tools and the hypotheses kept beside the preferences.
    tools: Vec<LearnedTool>,
    hypotheses: Vec<Hypothesis>,
    /// The checkpoints and the count of new folders since the last.
    book: Book,
    /// The tool calls of the last workbench session on this series.
    trace: Vec<Step>,
    /// The formula typed into the pane, and what it gave.
    formula: String,
    formula_lines: Vec<String>,
    focus: Option<String>,
    opened_file: Option<PathBuf>,
    note: String,
    selected: Option<usize>,
    compare: Option<usize>,
    ask_folder: AskFolder,
    ask_save: AskSave,
    ask_data: AskData,
    find_tool: FindTool,
    start: StartCommand,
    model: String,
    data_file: Option<PathBuf>,
    steps: String,
    log: VecDeque<String>,
    /// True while the last log line is a carriage-return progress revision.
    log_open: bool,
    session: Option<(PathBuf, Box<dyn Session>)>,
    /// Train, Eval, or Export captured while the PATH walk is still running.
    held: Option<HeldLaunch>,
    /// The latest tool answer had no finished result yet.
    tool_pending: bool,
}

impl RunForgeApp {
    pub fn open(prefs_dir: PathBuf) -> Self {
        let prefs = read_prefs(&prefs_dir);
        let mut app = Self {
            prefs_dir,
            prefs,
            history: None,
            bench_rows: Vec::new(),
            bench_notes: Vec::new(),
            series: None,
            reading: None,
            instrument_cache: None,
            memory_line: String::new(),
            earlier: Vec::new(),
            ledger: Ledger::default(),
            sidecar_status: String::new(),
            sidecar_answer: String::new(),
            orientation_blocked: false,
            ask: None,
            tools: Vec::new(),
            hypotheses: Vec::new(),
            book: Book::default(),
            trace: Vec::new(),
            formula: String::new(),
            formula_lines: Vec::new(),
            focus: None,
            opened_file: None,
            note: String::new(),
            selected: None,
            compare: None,
            ask_folder: Box::new(rfd_folder),
            ask_save: Box::new(rfd_save),
            ask_data: Box::new(rfd_data),
            find_tool: Box::new(tool_answer),
            start: Box::new(start_installed),
            model: String::new(),
            data_file: None,
            steps: String::new(),
            log: VecDeque::new(),
            log_open: false,
            session: None,
            held: None,
            tool_pending: false,
        };
        if let Some(folder) = app.prefs.last_folder.clone() {
            app.load_folder(folder);
        }
        app
    }

    fn load_folder(&mut self, folder: PathBuf) {
        self.held = None;
        match load_folder(&folder) {
            Ok((path, history)) => {
                self.clear_series();
                self.note.clear();
                self.opened_file = Some(path);
                self.selected = history
                    .display_order()
                    .first()
                    .map(|&position| history.entries[position].file_index);
                self.compare = None;
                self.bench_rows = build_bench_rows(&history);
                self.bench_notes = notes(&history);
                self.history = Some(history);
                self.prefs.set_folder(&folder);
                if let Err(error) = write_prefs(&self.prefs_dir, &self.prefs) {
                    self.note = format!("could not save preferences: {error}");
                }
            }
            Err(HistoryError::NotFound) => self.load_series(folder),
            Err(error) => {
                self.note = error.to_string();
            }
        }
    }

    fn clear_series(&mut self) {
        self.series = None;
        self.reading = None;
        self.instrument_cache = None;
        self.memory_line.clear();
        self.earlier.clear();
        self.ledger = Ledger::default();
        self.sidecar_status.clear();
        self.sidecar_answer.clear();
        self.orientation_blocked = false;
        self.ask = None;
        self.trace.clear();
        self.formula_lines.clear();
        self.focus = None;
    }

    fn load_series(&mut self, folder: PathBuf) {
        match load_series_folder(&folder) {
            Ok(board) => {
                self.note.clear();
                let reading = read_board(&board);
                self.memory_line = recall(&self.prefs_dir, &board).unwrap_or_default();
                let today = report_date().unwrap_or_default();
                match visit_board(&self.prefs_dir, &board, &today) {
                    Ok(visit) => {
                        self.ledger = visit.ledger;
                        self.book = visit.state.book;
                        self.hypotheses = visit.state.hypotheses;
                        self.tools = visit.state.tools;
                        if let Some(number) = visit.checkpoint {
                            self.note = format!("Checkpoint {number} judged the bench.");
                        }
                        if self.memory_line.is_empty() {
                            let bare = reading.lines().join("\n");
                            if let Err(error) = remember(&self.prefs_dir, &board, &bare) {
                                self.note = format!("could not remember the reading: {error}");
                            } else {
                                self.memory_line = bare;
                            }
                        }
                    }
                    Err(error) => {
                        // Keep the folder readable without presenting an uncommitted verdict.
                        self.ledger = ledger_for(&self.prefs_dir, &board);
                        self.book = read_book(&self.prefs_dir);
                        self.hypotheses = read_hypotheses(&self.prefs_dir);
                        self.tools = read_tools(&self.prefs_dir);
                        self.note = format!("could not keep this weighing: {error}");
                    }
                }
                self.earlier = earlier_readings(&self.prefs_dir, &board);
                self.trace.clear();
                self.formula_lines.clear();
                self.tool_pending = false;
                self.history = None;
                self.bench_rows.clear();
                self.bench_notes.clear();
                self.selected = None;
                self.compare = None;
                self.sidecar_status.clear();
                self.sidecar_answer.clear();
                self.orientation_blocked = false;
                self.ask = None;
                self.focus = None;
                self.opened_file = Some(folder.clone());
                self.instrument_cache = Some(InstrumentCache::build(
                    &board,
                    &self.ledger,
                    &self.hypotheses,
                    &self.tools,
                    &self.book,
                ));
                self.reading = Some(reading);
                self.series = Some(board);
                self.prefs.set_folder(&folder);
                if let Err(error) = write_prefs(&self.prefs_dir, &self.prefs) {
                    self.note = format!("could not save preferences: {error}");
                }
            }
            Err(error) => {
                self.note = format!("no run_history.json in this folder, and {error}");
            }
        }
    }

    fn instrument(&mut self, ui: &mut egui::Ui) {
        self.poll_sidecar();
        if self.series.is_none() || self.reading.is_none() {
            return;
        }
        let today = report_date();
        let cache_stale = self
            .instrument_cache
            .as_ref()
            .is_none_or(|cache| cache.date != today);
        if cache_stale && let Some(board) = self.series.as_ref() {
            self.instrument_cache = Some(InstrumentCache::build(
                board,
                &self.ledger,
                &self.hypotheses,
                &self.tools,
                &self.book,
            ));
        }
        let action = {
            let Some(board) = self.series.as_ref() else {
                return;
            };
            let Some(reading) = self.reading.as_ref() else {
                return;
            };
            let Some(cache) = self.instrument_cache.as_ref() else {
                return;
            };
            let mut view = SidecarView {
                memory: &self.memory_line,
                status: &self.sidecar_status,
                answer: &self.sidecar_answer,
                can_ask: self.ask.is_none(),
                blocked: self.orientation_blocked,
                tools: &self.tools,
                trace: &self.trace,
                formula: &mut self.formula,
                formula_lines: &self.formula_lines,
            };
            draw_instrument(ui, board, reading, cache, &mut view, self.focus.as_deref())
        };
        match action {
            InstrumentAction::Ask => {
                self.orientation_blocked = false;
                self.sidecar_status = "The workbench is running on the local model.".to_string();
                self.sidecar_answer.clear();
                self.trace.clear();
                let today_str = today.unwrap_or_default();
                if let Some(board) = self.series.as_ref() {
                    self.ask = Some(start_bench(
                        Workbench::new(
                            bench_board(board),
                            self.tools.clone(),
                            self.hypotheses.clone(),
                            &today_str,
                        )
                        .knowing(known_runs(&self.prefs_dir)),
                    ));
                }
            }
            InstrumentAction::TryFormula => {
                if let Some(board) = self.series.as_ref() {
                    self.formula_lines = match evaluate(board, &self.formula, &self.tools) {
                        Ok(column) => column.lines(),
                        Err(reason) => vec![reason],
                    };
                }
            }
            InstrumentAction::SaveReport => {
                if let Some(board) = self.series.as_ref() {
                    let name = report_file_name(board, today.as_deref());
                    let text = match self.instrument_cache.as_ref() {
                        Some(cache) if cache.date == today => cache.report.clone(),
                        _ => comparison_report_full(
                            board,
                            today.as_deref(),
                            &self.ledger,
                            &self.hypotheses,
                            &self.tools,
                            &self.book,
                        ),
                    };
                    self.save_text(&name, &text);
                }
            }
            InstrumentAction::Focus(name) => {
                if self.focus.as_deref() == Some(name.as_str()) {
                    self.focus = None;
                } else {
                    self.focus = Some(name);
                }
            }
            InstrumentAction::None => {}
        }
    }

    fn poll_sidecar(&mut self) {
        let Some(rx) = &self.ask else {
            return;
        };
        match rx.try_recv() {
            Ok(BenchReply::Done {
                model,
                digest,
                bench,
                stopped,
            }) => {
                self.ask = None;
                // The digest names the weights that ran, not just the tag.
                let model = match digest {
                    Some(digest) => format!("{model} ({})", &digest[..digest.len().min(12)]),
                    None => model,
                };
                self.keep_session(&model, &bench, &stopped);
            }
            Ok(BenchReply::Absent(text)) => {
                self.ask = None;
                self.sidecar_status = text;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.ask = None;
                if self.sidecar_answer.is_empty() {
                    self.sidecar_status = "The local model did not answer.".to_string();
                }
            }
        }
    }

    /// Keep what a finished session learned, and show its calls.
    fn keep_session(&mut self, model: &str, bench: &Workbench, stopped: &str) {
        self.trace = bench.steps.clone();
        self.sidecar_status = format!("{model}: {stopped}");
        self.orientation_blocked = bench.note_dropped;
        self.sidecar_answer = bench.note.clone().unwrap_or_default();
        let Some(board) = self.series.clone() else {
            return;
        };
        let saved = save_session(
            &self.prefs_dir,
            &board,
            bench,
            &self.tools,
            &self.hypotheses,
        );
        self.tools = read_tools(&self.prefs_dir);
        self.hypotheses = read_hypotheses(&self.prefs_dir);
        self.book = read_book(&self.prefs_dir);
        self.instrument_cache = None;
        if let Err(error) = saved {
            self.note = format!("could not keep the workbench: {error}");
            return;
        }
        if let (Some(note), Some(reading)) = (&bench.note, &self.reading) {
            let kept = format!("{}\n\n{model}: {note}", reading.lines().join("\n"));
            if remember(&self.prefs_dir, &board, &kept).is_ok() {
                self.memory_line = kept;
                self.earlier = earlier_readings(&self.prefs_dir, &board);
            }
        }
    }

    fn pick_folder(&mut self) {
        let prefs = self.prefs.clone();
        let Some(folder) = (self.ask_folder)(&prefs) else {
            return;
        };
        self.load_folder(folder);
    }

    fn set_theme(&mut self, theme: Theme) {
        self.prefs.set_theme(theme);
        if let Err(error) = write_prefs(&self.prefs_dir, &self.prefs) {
            self.note = format!("could not save preferences: {error}");
        }
    }

    fn save_text(&mut self, suggested: &str, text: &str) {
        let Some(path) = (self.ask_save)(suggested) else {
            return;
        };
        match std::fs::write(&path, text) {
            Ok(()) => self.note = format!("Wrote {}", home_relative(&path)),
            Err(error) => self.note = format!("could not write the export: {error}"),
        }
    }
}

impl eframe::App for RunForgeApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_session();
        let visuals = match self.prefs.theme {
            Theme::Dark => egui::Visuals::dark(),
            Theme::Light => egui::Visuals::light(),
        };
        // The root Ui is built before this runs, so the context update only
        // reaches the next frame. This frame's widgets read the Ui copy.
        ui.ctx().set_visuals(visuals.clone());
        *ui.visuals_mut() = visuals;
        egui::Panel::top("bar").show(ui, |ui| self.toolbar(ui));
        if !self.note.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(&self.note).color(ink(ui.visuals().dark_mode).note));
        }
        let series_open = self.series.is_some() && self.history.is_none();
        let bench_open = self.history.is_some() || self.session.is_some();
        if series_open {
            self.instrument(ui);
        } else if bench_open {
            egui::Panel::bottom("log").show(ui, |ui| self.log_panel(ui));
            self.bench(ui);
        } else {
            ui.add_space(24.0);
            ui.label("Open a folder. Backpropagate writes run_history.json. A series folder holds run-config files, in the folder or one level down.");
        }
        // Process Stop, edits and folder changes before a pending lookup can launch.
        self.resume_held();
        if self.session.is_some() || self.held.is_some() || self.tool_pending || self.ask.is_some()
        {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
        }
    }
}

impl RunForgeApp {
    fn toolbar(&mut self, ui: &mut egui::Ui) {
        enum ToolbarAction {
            OpenFolder,
            ExportList,
            ExportCurve(usize),
            ExportEntry(usize),
            ToggleTheme,
        }
        let mut action: Option<ToolbarAction> = None;
        ui.horizontal(|ui| {
            ui.heading(format!("RunForge {VERSION}"));
            if ui.button("Open folder").clicked() {
                action = Some(ToolbarAction::OpenFolder);
            }
            if let Some(history) = self.history.as_ref() {
                if ui.button("Export list").clicked() {
                    action = Some(ToolbarAction::ExportList);
                }
                if let Some(entry) = self.selected.and_then(|index| history.get(index)) {
                    if ui.button("Export curve").clicked() {
                        action = Some(ToolbarAction::ExportCurve(entry.file_index));
                    }
                    if ui.button("Export entry").clicked() {
                        action = Some(ToolbarAction::ExportEntry(entry.file_index));
                    }
                }
            }
            let theme_label = match self.prefs.theme {
                Theme::Dark => "Light",
                Theme::Light => "Dark",
            };
            if ui.button(theme_label).clicked() {
                action = Some(ToolbarAction::ToggleTheme);
            }
        });
        match action {
            Some(ToolbarAction::OpenFolder) => self.pick_folder(),
            Some(ToolbarAction::ExportList) => {
                if let Some(text) = self.history.as_ref().map(list_csv) {
                    self.save_text("runs.csv", &text);
                }
            }
            Some(ToolbarAction::ExportCurve(index)) => {
                let payload = self
                    .history
                    .as_ref()
                    .and_then(|history| history.get(index))
                    .map(|entry| (format!("{}.csv", entry.run_id), curve_csv(entry)));
                if let Some((name, text)) = payload {
                    self.save_text(&name, &text);
                }
            }
            Some(ToolbarAction::ExportEntry(index)) => {
                let payload = self
                    .history
                    .as_ref()
                    .and_then(|history| history.get(index))
                    .map(|entry| (format!("{}.json", entry.run_id), entry_json(entry)));
                if let Some((name, text)) = payload {
                    self.save_text(&name, &text);
                }
            }
            Some(ToolbarAction::ToggleTheme) => {
                let next = match self.prefs.theme {
                    Theme::Dark => Theme::Light,
                    Theme::Light => Theme::Dark,
                };
                self.set_theme(next);
            }
            None => {}
        }
        if let Some(path) = &self.opened_file {
            ui.label(home_relative(path));
        }
        if self.history.is_some() || self.session.is_some() {
            self.launch_form(ui);
        }
    }

    fn launch_form(&mut self, ui: &mut egui::Ui) {
        let answer = (self.find_tool)();
        self.tool_pending = matches!(answer, ToolAnswer::Pending);
        let missing = matches!(answer, ToolAnswer::Ready(None));
        let data_label = self
            .data_file
            .as_ref()
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str())
            .unwrap_or("No data file")
            .to_string();
        let mut output_field = self
            .output_dir()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        ui.separator();
        ui.horizontal(|ui| {
            let model_label = ui.label("Model");
            let model_id = ui.make_persistent_id("launch-model");
            let model_ak = take_text_actions(ui, model_id, &mut self.model);
            let model_field = ui
                .add(
                    egui::TextEdit::singleline(&mut self.model)
                        .id(model_id)
                        .desired_width(160.0),
                )
                .labelled_by(model_label.id);
            ui.ctx().accesskit_node_builder(model_field.id, |node| {
                node.set_label("Model");
                node.add_action(egui::accesskit::Action::SetValue);
                node.add_action(egui::accesskit::Action::ReplaceSelectedText);
            });
            if model_ak || model_field.changed() {
                self.held = None;
            }
            ui.label("Data file");
            ui.label(&data_label);
            if ui.button("Browse").clicked() {
                self.on_browse();
            }
            let steps_label = ui.label("Steps");
            let steps_id = ui.make_persistent_id("launch-steps");
            let steps_ak = take_text_actions(ui, steps_id, &mut self.steps);
            let steps_field = ui
                .add(
                    egui::TextEdit::singleline(&mut self.steps)
                        .id(steps_id)
                        .desired_width(72.0),
                )
                .labelled_by(steps_label.id);
            ui.ctx().accesskit_node_builder(steps_field.id, |node| {
                node.set_label("Steps");
                node.add_action(egui::accesskit::Action::SetValue);
                node.add_action(egui::accesskit::Action::ReplaceSelectedText);
            });
            if steps_ak || steps_field.changed() {
                self.held = None;
            }
            let output_label = ui.label("Output folder");
            let output_id = ui.make_persistent_id("launch-output-folder");
            let output_widget = ui
                .add(
                    egui::TextEdit::singleline(&mut output_field)
                        .id(output_id)
                        .desired_width(220.0)
                        .interactive(false),
                )
                .labelled_by(output_label.id);
            ui.ctx().accesskit_node_builder(output_widget.id, |node| {
                node.set_label("Output folder");
            });
        });
        if missing {
            ui.label(MISSING_TOOL);
        }
        ui.horizontal(|ui| {
            if ui.button("Train").clicked() {
                self.on_train();
            }
            if ui.button("Eval").clicked() {
                self.on_eval();
            }
            if ui.button("Export model").clicked() {
                self.on_export();
            }
            if ui.button("Stop").clicked() {
                self.on_stop();
            }
        });
    }

    fn log_panel(&self, ui: &mut egui::Ui) {
        ui.label("Log");
        egui::ScrollArea::vertical()
            .max_height(120.0)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                if self.log.is_empty() {
                    ui.label("No log yet.");
                    return;
                }
                for line in &self.log {
                    ui.label(line);
                }
            });
    }

    fn bench(&mut self, ui: &mut egui::Ui) {
        let mut select_row: Option<usize> = None;
        let mut compare_row: Option<usize> = None;
        let mut clear_compare = false;
        {
            let Some(history) = self.history.as_ref() else {
                return;
            };
            let primary = self.selected.and_then(|index| history.get(index));
            let compare = self
                .compare
                .and_then(|index| history.get(index))
                .filter(|entry| Some(entry.file_index) != self.selected);
            let diffs = match (primary, compare) {
                (Some(left), Some(right)) => {
                    hyperparameter_diffs(&left.hyperparameters, &right.hyperparameters)
                }
                _ => Vec::new(),
            };

            egui::Panel::left("runs").exact_size(460.0).show(ui, |ui| {
                ui.label("Status, model, final loss, started. Newest first.");
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for row in &self.bench_rows {
                        // The list is 460px and does not scroll sideways. The label
                        // gives up width so Compare stays inside the panel.
                        let chosen = self.selected == Some(row.file_index);
                        let mut select = false;
                        let mut compare_clicked = false;
                        egui::Sides::new().shrink_left().truncate().show(
                            ui,
                            |ui| {
                                if ui
                                    .add(egui::Button::selectable(chosen, &row.label).truncate())
                                    .clicked()
                                {
                                    select = true;
                                }
                            },
                            |ui| {
                                let btn = ui.small_button("Compare");
                                let target = if row.run_id.is_empty() {
                                    row.label.as_str()
                                } else {
                                    row.run_id.as_str()
                                };
                                ui.ctx().accesskit_node_builder(btn.id, |node| {
                                    node.set_label(format!("Compare {target}"));
                                });
                                if btn.clicked() {
                                    compare_clicked = true;
                                }
                            },
                        );
                        if select && !chosen {
                            select_row = Some(row.file_index);
                        }
                        if compare_clicked {
                            compare_row = Some(row.file_index);
                        }
                    }
                });
            });
            egui::CentralPanel::default().show(ui, |ui| {
                for line in &self.bench_notes {
                    ui.label(line);
                }
                if self.compare.is_some() && ui.button("Clear compare").clicked() {
                    clear_compare = true;
                }
                match primary {
                    Some(entry) => {
                        draw_chart(ui, entry, compare);
                        draw_entry(ui, entry);
                        if let Some(other) = compare {
                            ui.add_space(8.0);
                            ui.heading(format!("Compared with {}", other.run_id));
                            draw_entry(ui, other);
                            draw_diffs(ui, &diffs);
                        }
                    }
                    None => {
                        ui.label("Select a run.");
                    }
                }
            });
        }
        if let Some(index) = select_row {
            self.held = None;
            self.selected = Some(index);
        }
        if let Some(index) = compare_row {
            self.arm_compare(index);
        }
        if clear_compare {
            self.compare = None;
        }
    }

    fn arm_compare(&mut self, file_index: usize) {
        if self.selected == Some(file_index) {
            return;
        }
        if self.selected.is_none() {
            self.held = None;
            self.selected = Some(file_index);
            return;
        }
        self.compare = Some(file_index);
    }

    fn poll_session(&mut self) {
        let (lines, code) = {
            let Some((_, session)) = self.session.as_mut() else {
                return;
            };
            let mut lines = session.take_lines();
            let code = session.finished();
            if code.is_some() {
                lines.extend(session.take_lines());
            }
            (lines, code)
        };
        for update in lines {
            apply_log_update(&mut self.log, &mut self.log_open, update);
        }
        let Some(code) = code else {
            return;
        };
        // Completion belongs to the launch folder, even if the user navigated away.
        if let Some((folder, _)) = self.session.take()
            && self.output_dir().as_ref() == Some(&folder)
        {
            self.load_folder(folder);
        }
        if self.note.is_empty() {
            self.note = exit_note(code);
        }
    }

    fn output_dir(&self) -> Option<PathBuf> {
        self.history.as_ref()?;
        self.opened_file
            .as_ref()
            .and_then(|path| path.parent())
            .map(Path::to_path_buf)
    }

    fn selected_entry(&self) -> Option<RunEntry> {
        let history = self.history.as_ref()?;
        let index = self.selected?;
        history.get(index).cloned()
    }

    fn begin(&mut self) -> Result<Begin, &'static str> {
        // Even an invalid replacement request supersedes the previous click.
        self.held = None;
        bust_tool_cache();
        if self.session.is_some() {
            return Err(ALREADY_RUNNING);
        }
        let program = match (self.find_tool)() {
            ToolAnswer::Ready(Some(program)) => Some(program),
            ToolAnswer::Ready(None) => return Err(MISSING_TOOL),
            ToolAnswer::Pending => None,
        };
        let Some(output) = self.output_dir() else {
            return Err(OPEN_FOLDER);
        };
        Ok(match program {
            Some(program) => Begin::Now(program, output),
            None => Begin::Later(output),
        })
    }

    fn finish_begin(&mut self, begin: Begin, args: Vec<String>) {
        match begin {
            Begin::Now(program, cwd) => {
                self.launch(program, args, cwd);
            }
            Begin::Later(cwd) => {
                self.held = Some(HeldLaunch { args, cwd });
                self.note.clear();
            }
        }
    }

    fn resume_held(&mut self) {
        if self.held.is_none() || self.session.is_some() {
            return;
        }
        let program = match (self.find_tool)() {
            ToolAnswer::Pending => return,
            ToolAnswer::Ready(None) => {
                self.held = None;
                self.note = MISSING_TOOL.to_string();
                return;
            }
            ToolAnswer::Ready(Some(program)) => program,
        };
        let Some(held) = self.held.take() else {
            return;
        };
        if self.output_dir().as_ref() == Some(&held.cwd) {
            self.launch(program, held.args, held.cwd);
        }
    }

    fn on_browse(&mut self) {
        let Some(path) = (self.ask_data)() else {
            return;
        };
        self.held = None;
        self.data_file = Some(path);
    }

    fn on_train(&mut self) {
        let begin = match self.begin() {
            Ok(begin) => begin,
            Err(text) => {
                self.note = text.to_string();
                return;
            }
        };
        let Some(data) = self.data_file.clone() else {
            self.note = NEED_DATA.to_string();
            return;
        };
        let output = match &begin {
            Begin::Now(_, output) | Begin::Later(output) => output.clone(),
        };
        match train_args(&self.model, &data, &self.steps, &output) {
            Ok(args) => self.finish_begin(begin, args),
            Err(text) => self.note = text.to_string(),
        }
    }

    fn on_eval(&mut self) {
        let begin = match self.begin() {
            Ok(begin) => begin,
            Err(text) => {
                self.note = text.to_string();
                return;
            }
        };
        let Some(entry) = self.selected_entry() else {
            self.note = SELECT_RUN.to_string();
            return;
        };
        let output = match &begin {
            Begin::Now(_, output) | Begin::Later(output) => output.clone(),
        };
        match eval_args(&entry.run_id, &output) {
            Ok(args) => self.finish_begin(begin, args),
            Err(text) => self.note = text.to_string(),
        }
    }

    fn on_export(&mut self) {
        let begin = match self.begin() {
            Ok(begin) => begin,
            Err(text) => {
                self.note = text.to_string();
                return;
            }
        };
        let Some(entry) = self.selected_entry() else {
            self.note = SELECT_RUN.to_string();
            return;
        };
        if entry.checkpoint_path.is_empty() {
            self.note = NO_CHECKPOINT.to_string();
            return;
        }
        let output = match &begin {
            Begin::Now(_, output) | Begin::Later(output) => output.clone(),
        };
        match export_args(&entry.checkpoint_path, &output) {
            Ok(args) => self.finish_begin(begin, args),
            Err(text) => self.note = text.to_string(),
        }
    }

    fn on_stop(&mut self) {
        if self.held.take().is_some() {
            self.note = "Pending launch cancelled.".to_string();
            return;
        }
        let Some((_, session)) = self.session.as_mut() else {
            self.note = NOTHING_RUNNING.to_string();
            return;
        };
        session.stop();
    }

    fn launch(&mut self, program: PathBuf, args: Vec<String>, cwd: PathBuf) {
        let request = LaunchRequest {
            program,
            args,
            cwd: cwd.clone(),
        };
        match (self.start)(request) {
            Ok(session) => {
                self.session = Some((cwd, session));
                self.log.clear();
                self.log_open = false;
                self.note.clear();
            }
            Err(text) => self.note = text.to_string(),
        }
    }
}

fn rfd_folder(prefs: &Prefs) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new();
    if let Some(folder) = &prefs.last_folder {
        dialog = dialog.set_directory(folder);
    }
    dialog.pick_folder()
}

fn rfd_save(suggested: &str) -> Option<PathBuf> {
    rfd::FileDialog::new().set_file_name(suggested).save_file()
}

fn rfd_data() -> Option<PathBuf> {
    rfd::FileDialog::new().pick_file()
}

fn build_bench_rows(history: &History) -> Vec<Row> {
    history
        .display_order()
        .into_iter()
        .map(|position| {
            let entry = &history.entries[position];
            Row {
                file_index: entry.file_index,
                run_id: entry.run_id.clone(),
                label: row_label(entry),
            }
        })
        .collect()
}

fn row_label(entry: &RunEntry) -> String {
    let loss = entry
        .final_loss
        .map(format_f64)
        .unwrap_or_else(|| "—".to_string());
    let model = dash(&entry.model_name);
    let status = dash(&entry.status);
    let started = dash(&entry.started_at);
    format!("{status}   {model}   {loss}   {started}")
}

fn dash(text: &str) -> &str {
    if text.is_empty() { "—" } else { text }
}

fn notes(history: &History) -> Vec<String> {
    let mut lines = Vec::new();
    if history.skipped > 0 {
        lines.push(format!(
            "{} entries skipped because they had no run id",
            history.skipped
        ));
    }
    if history.duplicate_ids > 0 {
        lines.push(format!(
            "{} run ids appear more than once",
            history.duplicate_ids
        ));
    }
    if !history.schema_notes.is_empty() {
        lines.push(format!(
            "Some entries use schema {}. Known fields are still shown.",
            history.schema_notes.join(", ")
        ));
    }
    lines
}

fn draw_chart(ui: &mut egui::Ui, primary: &RunEntry, compare: Option<&RunEntry>) {
    let ink = ink(ui.visuals().dark_mode);
    let primary_empty = !primary
        .loss
        .iter()
        .any(|sample| matches!(sample, LossSample::Point(_)));
    let compare_empty = compare.is_none_or(|entry| {
        !entry
            .loss
            .iter()
            .any(|sample| matches!(sample, LossSample::Point(_)))
    });
    if primary_empty && compare_empty {
        ui.label("No stored loss for this run.");
    } else {
        Plot::new("loss")
            .height(360.0)
            .legend(egui_plot::Legend::default())
            .x_axis_label("stored sample")
            .y_axis_label("loss")
            .show(ui, |plot| {
                draw_series(plot, &primary.run_id, ink.curve, &primary.loss);
                if let Some(other) = compare {
                    draw_series(plot, &other.run_id, ink.curve_b, &other.loss);
                }
            });
    }
    ui.label("The chart is the stored samples, in file order.");
}

fn draw_series(plot: &mut egui_plot::PlotUi<'_>, name: &str, color: Color32, loss: &[LossSample]) {
    for (index, segment) in curve_segments(loss).into_iter().enumerate() {
        let label = if index == 0 { name } else { "" };
        plot.line(
            Line::new(label, PlotPoints::new(segment))
                .color(color)
                .width(2.0),
        );
    }
    let points = finite_points(loss);
    if !points.is_empty() {
        plot.points(
            Points::new("", PlotPoints::new(points))
                .color(color)
                .radius(3.0),
        );
    }
}

fn draw_entry(ui: &mut egui::Ui, entry: &RunEntry) {
    ui.add_space(8.0);
    ui.heading(&entry.run_id);
    line(ui, "Status", &entry.status);
    line(ui, "Model", &entry.model_name);
    line(ui, "Dataset", &entry.dataset_info);
    line(ui, "Kind", &entry.session_kind);
    line(ui, "Steps", &entry.steps);
    if let Some(duration) = entry.duration_seconds {
        line(ui, "Duration (seconds)", &format_f64(duration));
    }
    line(ui, "Started", &entry.started_at);
    line(ui, "Completed", &entry.completed_at);
    if let Some(loss) = entry.final_loss {
        line(ui, "Final loss", &format_f64(loss));
    }
    line(ui, "Dataset hash", &entry.dataset_hash);
    line(ui, "Checkpoint", &entry.checkpoint_path);
    if !entry.export_paths.is_empty() {
        line(ui, "Exports", &entry.export_paths.join(", "));
    }
    if !entry.failure_reason.is_empty() {
        ui.label(RichText::new(&entry.failure_reason).color(ink(ui.visuals().dark_mode).failure));
    }
    if let Some(eval) = &entry.eval_summary {
        draw_eval(ui, eval);
    }
}

fn draw_eval(ui: &mut egui::Ui, eval: &EvalSummary) {
    ui.label("Eval");
    if let Some(loss) = eval.held_out_loss {
        line(ui, "Held-out loss", &format_f64(loss));
    }
    if let Some(perplexity) = eval.perplexity {
        line(ui, "Perplexity", &format_f64(perplexity));
    }
    if let Some(n) = eval.eval_n {
        line(ui, "Scored items", &n.to_string());
    }
    if let Some(n) = eval.n_prompts {
        line(ui, "Prompts", &n.to_string());
    }
    for (name, score) in &eval.task_metrics {
        line(ui, name, &format_f64(*score));
    }
}

fn draw_diffs(ui: &mut egui::Ui, diffs: &[HyperDiff]) {
    ui.add_space(8.0);
    if diffs.is_empty() {
        ui.label("Hyperparameters match.");
        return;
    }
    ui.label("Hyperparameters that differ");
    for diff in diffs {
        let left = if diff.left.is_empty() {
            "absent"
        } else {
            diff.left.as_str()
        };
        let right = if diff.right.is_empty() {
            "absent"
        } else {
            diff.right.as_str()
        };
        ui.label(format!("{}: {left}  →  {right}", diff.key));
    }
}

fn line(ui: &mut egui::Ui, name: &str, value: &str) {
    if value.is_empty() {
        return;
    }
    ui.label(format!("{name}: {value}"));
}

/// A path for the window, with the user's home folder shown as `~`, so the account name stays off the screen.
pub(crate) fn home_relative(path: &std::path::Path) -> String {
    let shown = path.display().to_string();
    let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) else {
        return shown;
    };
    let home = home
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_string();
    if home.is_empty() {
        return shown;
    }
    let lower = shown.to_lowercase();
    let home_lower = home.to_lowercase();
    if lower == home_lower {
        return "~".to_string();
    }
    for sep in ['\\', '/'] {
        if lower.starts_with(&format!("{home_lower}{sep}")) && shown.is_char_boundary(home.len()) {
            return format!("~{}", &shown[home.len()..]);
        }
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::{RunForgeApp, ink};
    use crate::launch::{
        ALREADY_RUNNING, BAD_ARGUMENT, BAD_STEPS, LaunchRequest, LogUpdate, MISSING_TOOL,
        NEED_DATA, NO_CHECKPOINT, NOTHING_RUNNING, OPEN_FOLDER, SELECT_RUN, START_FAILED, Session,
        ToolAnswer,
    };
    use eframe::App;
    use eframe::egui::{self, Event};
    use runforge_core::{Theme, recall, remember, write_prefs};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    fn scratch(name: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "runforge-ui-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    struct Harness {
        ctx: egui::Context,
        frame: eframe::Frame,
        tick: f64,
    }

    impl Harness {
        fn new() -> Self {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            Self {
                ctx,
                frame: eframe::Frame::_new_kittest(),
                tick: 0.0,
            }
        }

        fn show(&mut self, app: &mut RunForgeApp, events: Vec<Event>) -> egui::FullOutput {
            self.tick += 1.0 / 60.0;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 780.0),
                )),
                time: Some(self.tick),
                events,
                ..Default::default()
            };
            let frame = &mut self.frame;
            self.ctx.run_ui(input, |ui| app.ui(ui, frame))
        }

        fn texts(output: &egui::FullOutput) -> Vec<String> {
            let Some(update) = &output.platform_output.accesskit_update else {
                return Vec::new();
            };
            let mut texts = Vec::new();
            for (_, node) in &update.nodes {
                if let Some(text) = node.label() {
                    texts.push(text.to_string());
                }
                if let Some(text) = node.value() {
                    texts.push(text.to_string());
                }
            }
            texts
        }

        fn clickable(output: &egui::FullOutput, needle: &str) -> egui::accesskit::NodeId {
            let mut exact = controls(output, needle, true);
            if exact.is_empty() {
                exact = controls(output, needle, false);
            }
            exact.sort_by(|left, right| {
                left.rect
                    .top()
                    .total_cmp(&right.rect.top())
                    .then_with(|| left.rect.left().total_cmp(&right.rect.left()))
            });
            exact
                .first()
                .map(|control| control.id)
                .unwrap_or_else(|| panic!("missing control"))
        }

        // Pointer hits are tested against the previous frame, and the run list
        // moves while it settles. The button's own click action does not.
        fn click(&mut self, app: &mut RunForgeApp, needle: &str) {
            self.show(app, Vec::new()).drop_without_applying_deltas();
            let output = self.show(app, Vec::new());
            let id = Self::clickable(&output, needle);
            output.drop_without_applying_deltas();
            self.activate(app, id);
        }

        fn activate(&mut self, app: &mut RunForgeApp, id: egui::accesskit::NodeId) {
            self.show(
                app,
                vec![Event::AccessKitActionRequest(
                    egui::accesskit::ActionRequest {
                        action: egui::accesskit::Action::Click,
                        target_tree: egui::accesskit::TreeId::ROOT,
                        target_node: id,
                        data: None,
                    },
                )],
            )
            .drop_without_applying_deltas();
        }
    }

    impl Harness {
        /// The text box with this placeholder, as a screen reader finds it.
        fn text_box(output: &egui::FullOutput, placeholder: &str) -> egui::accesskit::NodeId {
            let update = output.platform_output.accesskit_update.as_ref().unwrap();
            let (id, node) = update
                .nodes
                .iter()
                .find(|(_, node)| {
                    node.role() == egui::accesskit::Role::TextInput
                        && node.placeholder() == Some(placeholder)
                })
                .unwrap_or_else(|| panic!("missing text box"));
            assert!(node.supports_action(egui::accesskit::Action::SetValue));
            assert!(node.supports_action(egui::accesskit::Action::ReplaceSelectedText));
            *id
        }

        /// Sends a text action to a box, as UI Automation's SetValue does.
        fn put_text(
            &mut self,
            app: &mut RunForgeApp,
            placeholder: &str,
            action: egui::accesskit::Action,
            value: &str,
        ) {
            let output = self.show(app, Vec::new());
            let id = Self::text_box(&output, placeholder);
            output.drop_without_applying_deltas();
            self.show(
                app,
                vec![Event::AccessKitActionRequest(
                    egui::accesskit::ActionRequest {
                        action,
                        target_tree: egui::accesskit::TreeId::ROOT,
                        target_node: id,
                        data: Some(egui::accesskit::ActionData::Value(value.into())),
                    },
                )],
            )
            .drop_without_applying_deltas();
        }
    }

    fn sample_history() -> String {
        r#"[
            {"run_id":"older","status":"failed","model_name":"Alpha","started_at":"2026-01-01T00:00:00","final_loss":0.2,"loss_history":[1.0, null, 0.4],"failure_reason":"boom","hyperparameters":{"lr":0.1,"only":1},"schema_version":"2.0","eval":{"held_out_loss":1.5,"perplexity":4.0,"eval_n":8,"n_prompts":5,"task_metrics":{"f1":0.5}}},
            {"status":"skipped"},
            {"run_id":"newer","status":"completed","model_name":"Beta","session_kind":"single_run","started_at":"2026-02-01T00:00:00","completed_at":"2026-02-01T01:00:00","steps":"10","duration_seconds":3.5,"final_loss":0.4,"loss_history":[],"dataset_info":"notes","dataset_hash":"abc","checkpoint_path":"ckpt","export_paths":["out.gguf"],"hyperparameters":{"lr":0.2,"extra":1},"schema_version":"1.0"}
        ]"#
        .to_string()
    }

    fn write_history(dir: &Path) {
        std::fs::write(dir.join("run_history.json"), sample_history()).unwrap();
    }

    #[test]
    fn an_empty_window_asks_for_the_folder() {
        let dir = scratch("empty");
        let mut app = RunForgeApp::open(dir);
        let mut ui = Harness::new();
        let output = ui.show(&mut app, Vec::new());
        let texts = Harness::texts(&output);
        assert!(texts.iter().any(|text| text.contains("run_history.json")));
        assert!(texts.iter().any(|text| text.contains("RunForge")));
        assert!(texts.iter().all(|text| text != "Train"));
        output.drop_without_applying_deltas();
    }

    #[test]
    fn the_bench_draws_compares_and_exports() {
        let dir = scratch("bench");
        let folder = dir.join("runs");
        std::fs::create_dir(&folder).unwrap();
        write_history(&folder);
        let export = dir.join("export");
        std::fs::create_dir(&export).unwrap();
        let mut app = RunForgeApp::open(dir.join("prefs"));
        let chosen = folder.clone();
        app.ask_folder = Box::new(move |_| Some(chosen.clone()));
        let export_dir = export.clone();
        app.ask_save = Box::new(move |name| Some(export_dir.join(name)));

        let mut ui = Harness::new();
        ui.click(&mut app, "Open folder");
        assert_eq!(
            app.history.as_ref().map(|history| history.entries.len()),
            Some(2)
        );
        assert_eq!(app.selected, Some(2));
        ui.click(&mut app, "Compare");
        assert!(app.compare.is_none());
        let output = ui.show(&mut app, Vec::new());
        let texts = Harness::texts(&output);
        assert!(texts.iter().any(|text| text.contains("No stored loss")));
        assert!(texts.iter().any(|text| text.contains("skipped")));
        assert!(texts.iter().any(|text| text.contains("schema")));
        output.drop_without_applying_deltas();

        ui.click(&mut app, "Alpha");
        assert_eq!(app.selected, Some(0));
        ui.click(&mut app, "Compare");
        assert_eq!(app.compare, Some(2));
        let output = ui.show(&mut app, Vec::new());
        let texts = Harness::texts(&output);
        assert!(texts.iter().any(|text| text.contains("boom")));
        assert!(texts.iter().any(|text| text.contains("Held-out loss")));
        assert!(
            texts
                .iter()
                .any(|text| text.contains("Hyperparameters that differ") || text.contains("lr"))
        );
        assert!(texts.iter().any(|text| text.contains("absent")));
        assert!(texts.iter().any(|text| text.contains("stored samples")));
        assert!(texts.iter().any(|text| text.contains("in file order")));
        assert!(texts.iter().all(|text| !text.contains("at most 100")));
        output.drop_without_applying_deltas();

        ui.click(&mut app, "Clear compare");
        assert!(app.compare.is_none());

        ui.click(&mut app, "Export list");
        assert!(export.join("runs.csv").is_file());
        ui.click(&mut app, "Export curve");
        assert!(export.join("older.csv").is_file());
        ui.click(&mut app, "Export entry");
        assert!(export.join("older.json").is_file());

        ui.click(&mut app, "Light");
        assert_eq!(app.prefs.theme, Theme::Light);
        ui.click(&mut app, "Dark");
        assert_eq!(app.prefs.theme, Theme::Dark);

        app.selected = None;
        let output = ui.show(&mut app, Vec::new());
        let texts = Harness::texts(&output);
        assert!(texts.iter().any(|text| text.contains("Select a run")));
        output.drop_without_applying_deltas();
        app.selected = None;
        ui.click(&mut app, "Compare");
        assert_eq!(app.selected, Some(2));
    }

    #[test]
    fn a_cancelled_dialog_leaves_the_bench_alone() {
        let dir = scratch("cancel");
        let mut app = RunForgeApp::open(dir.join("prefs"));
        app.ask_folder = Box::new(|_| None);
        app.ask_save = Box::new(|_| None);
        let mut ui = Harness::new();
        ui.click(&mut app, "Open folder");
        assert!(app.history.is_none());
        assert!(app.note.is_empty());

        let folder = dir.join("runs");
        std::fs::create_dir(&folder).unwrap();
        write_history(&folder);
        let chosen = folder.clone();
        app.ask_folder = Box::new(move |_| Some(chosen.clone()));
        ui.click(&mut app, "Open folder");
        ui.click(&mut app, "Export list");
        assert!(app.note.is_empty());
        assert!(app.history.is_some());
    }

    #[test]
    fn a_bad_folder_and_a_failed_save_are_sentences() {
        let dir = scratch("bad");
        let empty = dir.join("empty");
        std::fs::create_dir(&empty).unwrap();
        let mut app = RunForgeApp::open(dir.join("prefs"));
        let chosen = empty.clone();
        app.ask_folder = Box::new(move |_| Some(chosen.clone()));
        app.ask_save = Box::new(|_| Some(PathBuf::from("runs.csv")));
        let mut ui = Harness::new();
        ui.click(&mut app, "Open folder");
        assert!(app.history.is_none());
        assert!(app.note.contains("run_history.json"));
        let output = ui.show(&mut app, Vec::new());
        assert!(
            Harness::texts(&output)
                .iter()
                .any(|text| text.contains("run_history.json"))
        );
        output.drop_without_applying_deltas();

        let folder = dir.join("runs");
        std::fs::create_dir(&folder).unwrap();
        write_history(&folder);
        let chosen = folder.clone();
        app.ask_folder = Box::new(move |_| Some(chosen.clone()));
        ui.click(&mut app, "Open folder");
        let blocked = dir.join("blocked");
        std::fs::create_dir(&blocked).unwrap();
        app.ask_save = Box::new(move |_| Some(blocked.clone()));
        ui.click(&mut app, "Export list");
        assert!(app.note.contains("could not write the export"));
    }

    #[test]
    fn opening_reloads_the_last_folder() {
        let dir = scratch("reload");
        let folder = dir.join("runs");
        std::fs::create_dir(&folder).unwrap();
        write_history(&folder);
        let prefs_dir = dir.join("prefs");
        let mut prefs = runforge_core::Prefs::default();
        prefs.set_folder(&folder);
        prefs.set_theme(Theme::Light);
        write_prefs(&prefs_dir, &prefs).unwrap();
        let app = RunForgeApp::open(prefs_dir);
        assert_eq!(
            app.history.as_ref().map(|history| history.entries.len()),
            Some(2)
        );
        assert_eq!(app.prefs.theme, Theme::Light);

        let missing = dir.join("missing-prefs");
        let mut prefs = runforge_core::Prefs::default();
        prefs.set_folder(&dir.join("nope"));
        write_prefs(&missing, &prefs).unwrap();
        let app = RunForgeApp::open(missing);
        assert!(app.history.is_none());
        assert!(!app.note.is_empty());
    }

    #[test]
    fn matching_hyperparameters_say_so() {
        let dir = scratch("match");
        let folder = dir.join("runs");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(
            folder.join("run_history.json"),
            r#"[{"run_id":"a","model_name":"Alpha","started_at":"2026-02-01T00:00:00","hyperparameters":{"lr":1},"loss_history":[0.5]},{"run_id":"b","model_name":"Beta","started_at":"2026-01-01T00:00:00","hyperparameters":{"lr":1},"loss_history":[0.4,0.2]}]"#,
        )
        .unwrap();
        let mut app = RunForgeApp::open(dir.join("prefs"));
        let chosen = folder.clone();
        app.ask_folder = Box::new(move |_| Some(chosen.clone()));
        let mut ui = Harness::new();
        ui.click(&mut app, "Open folder");
        assert_eq!(app.selected, Some(0));
        let output = ui.show(&mut app, Vec::new());
        let betas = controls(&output, "Beta", false);
        let compares = controls(&output, "Compare ", false);
        let id = betas.iter().find_map(|label| {
            compares
                .iter()
                .find(|compare| (compare.rect.center().y - label.rect.center().y).abs() < 8.0)
                .map(|compare| compare.id)
        });
        output.drop_without_applying_deltas();
        ui.activate(&mut app, id.expect("Beta's Compare button"));
        assert_eq!(app.compare, Some(1));
        let output = ui.show(&mut app, Vec::new());
        let texts = Harness::texts(&output);
        assert!(
            texts
                .iter()
                .any(|text| text.contains("Hyperparameters match"))
        );
        output.drop_without_applying_deltas();
    }

    #[test]
    fn a_file_for_a_prefs_dir_is_reported() {
        let dir = scratch("prefs-file");
        let blocker = dir.join("not-a-dir");
        std::fs::write(&blocker, b"x").unwrap();
        let mut app = RunForgeApp::open(blocker);
        let folder = dir.join("runs");
        std::fs::create_dir(&folder).unwrap();
        write_history(&folder);
        let chosen = folder.clone();
        app.ask_folder = Box::new(move |_| Some(chosen.clone()));
        let mut ui = Harness::new();
        ui.click(&mut app, "Open folder");
        assert!(app.note.contains("could not save preferences"));
        assert!(app.history.is_some());
        ui.click(&mut app, "Light");
        assert_eq!(app.prefs.theme, Theme::Light);
        assert!(app.note.contains("could not save preferences"));
    }

    #[test]
    fn duplicate_run_ids_are_named() {
        let dir = scratch("dup");
        let folder = dir.join("runs");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(
            folder.join("run_history.json"),
            r#"[{"run_id":"same","model_name":"Alpha"},{"run_id":"same","model_name":"Beta"}]"#,
        )
        .unwrap();
        let mut app = RunForgeApp::open(dir.join("prefs"));
        let chosen = folder.clone();
        app.ask_folder = Box::new(move |_| Some(chosen.clone()));
        let mut ui = Harness::new();
        ui.click(&mut app, "Open folder");
        let output = ui.show(&mut app, Vec::new());
        let texts = Harness::texts(&output);
        assert!(
            texts
                .iter()
                .any(|text| text.contains("appear more than once"))
        );
        output.drop_without_applying_deltas();
    }

    struct Seen {
        verb: String,
        data_ok: bool,
        output_ok: bool,
        cwd_ok: bool,
        has_model: bool,
        has_steps: bool,
        run_ok: bool,
        checkpoint_ok: bool,
    }

    fn inspect(request: &LaunchRequest, folder_name: &str) -> Seen {
        let args = &request.args;
        Seen {
            verb: args.first().cloned().unwrap_or_default(),
            data_ok: args
                .windows(2)
                .any(|pair| pair[0] == "--data" && pair[1] == "notes.json"),
            output_ok: args.windows(2).any(|pair| {
                pair[0] == "--output"
                    && Path::new(&pair[1])
                        .file_name()
                        .and_then(|name| name.to_str())
                        == Some(folder_name)
            }),
            cwd_ok: request.cwd.file_name().and_then(|name| name.to_str()) == Some(folder_name),
            has_model: args.iter().any(|arg| arg == "--model"),
            has_steps: args.iter().any(|arg| arg == "--steps"),
            run_ok: args.get(1).map(String::as_str) == Some("newer"),
            checkpoint_ok: args.get(1).map(String::as_str) == Some("ckpt"),
        }
    }

    struct Scripted {
        lines: Vec<String>,
        running: bool,
        stopped: Arc<AtomicBool>,
    }

    impl Session for Scripted {
        fn take_lines(&mut self) -> Vec<LogUpdate> {
            std::mem::take(&mut self.lines)
                .into_iter()
                .map(LogUpdate::Commit)
                .collect()
        }

        fn finished(&mut self) -> Option<i32> {
            if self.running { None } else { Some(0) }
        }

        fn stop(&mut self) {
            self.stopped.store(true, Ordering::Relaxed);
            self.running = false;
        }
    }

    fn open_runs(name: &str) -> (PathBuf, RunForgeApp, Harness) {
        let dir = scratch(name);
        let folder = dir.join("runs");
        std::fs::create_dir(&folder).unwrap();
        write_history(&folder);
        let mut app = RunForgeApp::open(dir.join("prefs"));
        let chosen = folder.clone();
        app.ask_folder = Box::new(move |_| Some(chosen.clone()));
        let mut ui = Harness::new();
        ui.click(&mut app, "Open folder");
        (folder, app, ui)
    }

    fn folder_name(folder: &Path) -> String {
        match folder.file_name().and_then(|name| name.to_str()) {
            Some(name) => name.to_string(),
            None => panic!("folder"),
        }
    }

    #[test]
    fn a_missing_tool_is_named_on_the_form() {
        let (_folder, mut app, mut ui) = open_runs("missing-tool");
        app.find_tool = Box::new(|| ToolAnswer::Ready(None));
        let output = ui.show(&mut app, Vec::new());
        let texts = Harness::texts(&output);
        assert!(texts.iter().any(|text| text == MISSING_TOOL));
        assert!(texts.iter().any(|text| text == "No data file"));
        assert!(texts.iter().any(|text| text == "No log yet."));
        assert!(texts.iter().any(|text| text == "Train"));
        output.drop_without_applying_deltas();
        ui.click(&mut app, "Train");
        assert_eq!(app.note, MISSING_TOOL);
        ui.click(&mut app, "Stop");
        assert_eq!(app.note, NOTHING_RUNNING);
    }

    #[test]
    fn train_sends_the_fields_and_stop_ends_it() {
        let (folder, mut app, mut ui) = open_runs("train");
        let name = folder_name(&folder);
        let seen = Arc::new(Mutex::new(Vec::<Seen>::new()));
        let seen_start = Arc::clone(&seen);
        let stopped = Arc::new(AtomicBool::new(false));
        let stopped_start = Arc::clone(&stopped);
        app.find_tool = Box::new(|| ToolAnswer::Ready(Some(PathBuf::from("backprop.exe"))));
        app.ask_data = Box::new(|| None);
        ui.click(&mut app, "Browse");
        assert!(app.data_file.is_none());
        app.ask_data = Box::new(|| Some(PathBuf::from("notes.json")));
        ui.click(&mut app, "Browse");
        assert_eq!(
            app.data_file
                .as_ref()
                .and_then(|path| path.file_name())
                .and_then(|file| file.to_str()),
            Some("notes.json")
        );
        app.start = Box::new(move |request| {
            let row = inspect(&request, &name);
            seen_start
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .push(row);
            Ok(Box::new(Scripted {
                lines: vec!["trainer ready".to_string()],
                running: true,
                stopped: Arc::clone(&stopped_start),
            }))
        });
        app.steps = "0".to_string();
        app.data_file = Some(PathBuf::from("notes.json"));
        ui.click(&mut app, "Train");
        assert_eq!(app.note, BAD_STEPS);
        app.steps.clear();
        app.data_file = None;
        ui.click(&mut app, "Train");
        assert_eq!(app.note, NEED_DATA);
        app.model = "small".to_string();
        app.steps = "12".to_string();
        app.data_file = Some(PathBuf::from("notes.json"));
        ui.click(&mut app, "Train");
        ui.click(&mut app, "Train");
        assert_eq!(app.note, ALREADY_RUNNING);
        ui.click(&mut app, "Eval");
        assert_eq!(app.note, ALREADY_RUNNING);
        ui.click(&mut app, "Export model");
        assert_eq!(app.note, ALREADY_RUNNING);
        let output = ui.show(&mut app, Vec::new());
        let texts = Harness::texts(&output);
        assert!(texts.iter().any(|text| text == "trainer ready"));
        output.drop_without_applying_deltas();
        let ok = {
            let rows = seen.lock().unwrap_or_else(|poison| poison.into_inner());
            rows.len() == 1
                && rows[0].verb == "train"
                && rows[0].data_ok
                && rows[0].output_ok
                && rows[0].cwd_ok
                && rows[0].has_model
                && rows[0].has_steps
        };
        assert!(ok);
        ui.click(&mut app, "Stop");
        assert!(stopped.load(Ordering::Relaxed));
        ui.show(&mut app, Vec::new()).drop_without_applying_deltas();
        assert!(app.session.is_none());
        assert!(app.note.starts_with("backprop exited"));
        assert!(app.history.is_some());
        ui.click(&mut app, "Stop");
        assert_eq!(app.note, NOTHING_RUNNING);
    }

    #[test]
    fn eval_and_export_use_the_selected_run() {
        let (folder, mut app, mut ui) = open_runs("eval");
        let name = folder_name(&folder);
        let seen = Arc::new(Mutex::new(Vec::<Seen>::new()));
        let seen_start = Arc::clone(&seen);
        let stopped = Arc::new(AtomicBool::new(false));
        app.find_tool = Box::new(|| ToolAnswer::Ready(Some(PathBuf::from("backprop.exe"))));
        app.start = Box::new(move |request| {
            let row = inspect(&request, &name);
            seen_start
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .push(row);
            Ok(Box::new(Scripted {
                lines: Vec::new(),
                running: false,
                stopped: Arc::clone(&stopped),
            }))
        });
        ui.click(&mut app, "Eval");
        ui.click(&mut app, "Export model");
        let ok = {
            let rows = seen.lock().unwrap_or_else(|poison| poison.into_inner());
            rows.len() == 2
                && rows[0].verb == "eval"
                && rows[0].run_ok
                && rows[0].output_ok
                && rows[0].cwd_ok
                && rows[1].verb == "export"
                && rows[1].checkpoint_ok
                && rows[1].output_ok
                && rows[1].cwd_ok
        };
        assert!(ok);
    }

    #[test]
    fn refused_commands_are_sentences() {
        let dir = scratch("refuse");
        let folder = dir.join("runs");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(
            folder.join("run_history.json"),
            r#"[{"run_id":"-nope","checkpoint_path":"-ckpt","model_name":"Alpha"}]"#,
        )
        .unwrap();
        let mut app = RunForgeApp::open(dir.join("prefs"));
        let chosen = folder.clone();
        app.ask_folder = Box::new(move |_| Some(chosen.clone()));
        app.find_tool = Box::new(|| ToolAnswer::Ready(Some(PathBuf::from("backprop.exe"))));
        app.start = Box::new(|_| Err(START_FAILED));
        app.data_file = Some(PathBuf::from("notes.json"));
        let mut ui = Harness::new();
        ui.click(&mut app, "Open folder");
        ui.click(&mut app, "Train");
        assert_eq!(app.note, START_FAILED);
        ui.click(&mut app, "Eval");
        assert_eq!(app.note, BAD_ARGUMENT);
        ui.click(&mut app, "Export model");
        assert_eq!(app.note, BAD_ARGUMENT);
    }

    #[test]
    fn an_empty_checkpoint_and_a_missing_folder_are_sentences() {
        let dir = scratch("empty-ckpt");
        let folder = dir.join("runs");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(
            folder.join("run_history.json"),
            r#"[{"run_id":"plain","model_name":"Alpha"}]"#,
        )
        .unwrap();
        let mut app = RunForgeApp::open(dir.join("prefs"));
        let chosen = folder.clone();
        app.ask_folder = Box::new(move |_| Some(chosen.clone()));
        app.find_tool = Box::new(|| ToolAnswer::Ready(Some(PathBuf::from("backprop.exe"))));
        let mut ui = Harness::new();
        ui.click(&mut app, "Open folder");
        ui.click(&mut app, "Export model");
        assert_eq!(app.note, NO_CHECKPOINT);
        app.selected = None;
        ui.click(&mut app, "Export model");
        assert_eq!(app.note, SELECT_RUN);
        ui.click(&mut app, "Eval");
        assert_eq!(app.note, SELECT_RUN);
        app.opened_file = None;
        ui.click(&mut app, "Train");
        assert_eq!(app.note, OPEN_FOLDER);
    }

    #[test]
    fn a_prefs_failure_on_exit_keeps_that_sentence() {
        let (folder, mut app, mut ui) = open_runs("exit-prefs");
        let name = folder_name(&folder);
        app.find_tool = Box::new(|| ToolAnswer::Ready(Some(PathBuf::from("backprop.exe"))));
        app.data_file = Some(PathBuf::from("notes.json"));
        app.start = Box::new(move |request| {
            let _ = inspect(&request, &name);
            Ok(Box::new(Scripted {
                lines: Vec::new(),
                running: false,
                stopped: Arc::new(AtomicBool::new(false)),
            }))
        });
        ui.click(&mut app, "Train");
        let blocker = scratch("exit-prefs-file").join("not-a-dir");
        std::fs::write(&blocker, b"x").unwrap();
        app.prefs_dir = blocker;
        ui.show(&mut app, Vec::new()).drop_without_applying_deltas();
        assert!(app.note.starts_with("could not save preferences"));
        assert!(!app.note.starts_with("backprop"));
    }

    #[test]
    fn a_running_session_requests_another_frame() {
        let dir = scratch("repaint");
        let mut app = RunForgeApp::open(dir);
        app.session = Some((
            PathBuf::new(),
            Box::new(Scripted {
                lines: Vec::new(),
                running: true,
                stopped: Arc::new(AtomicBool::new(false)),
            }),
        ));
        let mut ui = Harness::new();
        let output = ui.show(&mut app, Vec::new());
        let soon = output
            .viewport_output
            .values()
            .any(|viewport| viewport.repaint_delay <= std::time::Duration::from_millis(250));
        assert!(soon);
        output.drop_without_applying_deltas();
    }

    #[test]
    fn a_failed_open_keeps_stop_and_the_log() {
        let (folder, mut app, mut ui) = open_runs("failed-open");
        app.session = Some((
            folder.clone(),
            Box::new(Scripted {
                lines: vec!["still training".to_string()],
                running: true,
                stopped: Arc::new(AtomicBool::new(false)),
            }),
        ));
        ui.show(&mut app, Vec::new()).drop_without_applying_deltas();
        let Some(parent) = folder.parent() else {
            panic!("folder");
        };
        let empty = parent.join("no-history");
        let _ = std::fs::remove_dir_all(&empty);
        std::fs::create_dir(&empty).unwrap();
        app.ask_folder = Box::new(move |_| Some(empty.clone()));
        ui.click(&mut app, "Open folder");
        let output = ui.show(&mut app, Vec::new());
        let texts = Harness::texts(&output);
        let kept = texts.iter().any(|text| text == "Stop")
            && texts.iter().any(|text| text == "still training");
        assert!(kept);
        assert!(app.history.is_some());
        assert!(app.opened_file.is_some());
        output.drop_without_applying_deltas();
        app.session = Some((
            folder.clone(),
            Box::new(Scripted {
                lines: Vec::new(),
                running: false,
                stopped: Arc::new(AtomicBool::new(false)),
            }),
        ));
        let output = ui.show(&mut app, Vec::new());
        let texts = Harness::texts(&output);
        let reloaded = texts.iter().any(|text| text.contains("Beta"))
            && texts
                .iter()
                .all(|text| !text.contains("Open the folder where backpropagate wrote"));
        assert!(reloaded);
        output.drop_without_applying_deltas();
    }

    fn write_series(folder: &Path) {
        std::fs::write(
            folder.join("run-config-seed13.json"),
            r#"{
                "seed": 13,
                "model": "Qwen/Qwen2.5-7B-Instruct",
                "hyperparameters": {"method": "bf16 LoRA", "lora_r": 16, "target_modules": ["q_proj", "v_proj"]},
                "training_summary": {"final_loss": 0.7},
                "saturation_log": {"loss_curve": [
                    {"epoch": 0.0, "loss": 12.0, "lr": 0.0},
                    {"epoch": 7.0, "loss": 0.02, "lr": 0.0001},
                    {"epoch": 8.0, "loss": 0.08, "lr": 0.0}
                ]}
            }"#,
        )
        .unwrap();
    }

    fn pending_eval() -> (PathBuf, RunForgeApp) {
        let dir = scratch("pending-eval");
        let folder = dir.join("runs");
        std::fs::create_dir(&folder).unwrap();
        write_history(&folder);
        let mut app = RunForgeApp::open(dir.join("prefs"));
        app.load_folder(folder.clone());
        app.find_tool = Box::new(|| ToolAnswer::Pending);
        app.start = Box::new(|_| panic!("stale launch"));
        app.on_eval();
        assert!(app.held.is_some());
        (folder, app)
    }

    fn assert_cancelled(mut app: RunForgeApp) {
        app.find_tool = Box::new(|| ToolAnswer::Ready(Some(PathBuf::from("fake"))));
        app.resume_held();
        assert!(app.held.is_none());
        assert!(app.session.is_none());
    }

    #[test]
    fn waiting_eval_cannot_survive_stop_invalid_replacement_or_missing_tool() {
        let (_, mut app) = pending_eval();
        app.on_stop();
        assert_cancelled(app);

        let (_, mut app) = pending_eval();
        app.on_train();
        assert_eq!(app.note, NEED_DATA);
        assert_cancelled(app);

        let (_, mut app) = pending_eval();
        app.find_tool = Box::new(|| ToolAnswer::Ready(None));
        app.resume_held();
        assert_eq!(app.note, MISSING_TOOL);
        assert_cancelled(app);
    }

    #[test]
    fn changing_folder_cancels_waiting_eval_even_if_the_user_returns() {
        let (folder, mut app) = pending_eval();
        let other = scratch("other-history");
        write_history(&other);
        app.load_folder(other);
        assert!(app.held.is_none());
        app.load_folder(folder);
        assert_cancelled(app);
    }

    fn completed_eval() -> (PathBuf, RunForgeApp) {
        let (folder, mut app) = pending_eval();
        app.find_tool = Box::new(|| ToolAnswer::Ready(Some(PathBuf::from("fake"))));
        app.start = Box::new(|_| {
            Ok(Box::new(Scripted {
                lines: vec!["done".to_string()],
                running: false,
                stopped: Arc::new(AtomicBool::new(false)),
            }))
        });
        app.resume_held();
        assert!(app.session.is_some());
        (folder, app)
    }

    #[test]
    fn completion_refreshes_only_its_own_history_once() {
        let (folder, mut app) = completed_eval();
        app.selected = None;
        app.poll_session();
        assert!(app.selected.is_some());
        assert!(app.session.is_none());
        app.selected = None;
        app.poll_session();
        assert!(app.selected.is_none());

        let (_, mut app) = completed_eval();
        app.load_folder(folder.clone());
        app.selected = None;
        app.poll_session();
        assert_eq!(app.output_dir(), Some(folder));
        assert!(app.selected.is_none());
        assert!(app.session.is_none());
        assert_eq!(app.log.back().map(String::as_str), Some("done"));
    }

    #[test]
    fn completion_does_not_open_the_parent_of_a_series() {
        let (folder, mut app) = completed_eval();
        let series = folder.join("series");
        std::fs::create_dir(&series).unwrap();
        write_series(&series);
        app.load_folder(series.clone());
        assert!(app.series.is_some());
        app.poll_session();
        assert_eq!(app.opened_file, Some(series));
        assert!(app.history.is_none());
        assert!(app.series.is_some());
        assert!(app.session.is_none());
    }

    #[test]
    fn a_click_waits_without_calling_the_tool_missing() {
        let (folder, mut app, mut ui) = open_runs("walk-click");
        let name = folder_name(&folder);
        let pending = Arc::new(AtomicBool::new(true));
        let pending_find = Arc::clone(&pending);
        app.find_tool = Box::new(move || {
            if pending_find.load(Ordering::Relaxed) {
                ToolAnswer::Pending
            } else {
                ToolAnswer::Ready(Some(PathBuf::from("backprop.exe")))
            }
        });
        app.data_file = Some(PathBuf::from("notes.json"));
        let launched = Arc::new(AtomicBool::new(false));
        let launched_start = Arc::clone(&launched);
        let name_ok = Arc::new(AtomicBool::new(false));
        let name_ok_start = Arc::clone(&name_ok);
        app.start = Box::new(move |request| {
            let row = inspect(&request, &name);
            let program_ok =
                request.program.file_name().and_then(|file| file.to_str()) == Some("backprop.exe");
            name_ok_start.store(
                program_ok && row.verb == "train" && row.data_ok,
                Ordering::Relaxed,
            );
            launched_start.store(true, Ordering::Relaxed);
            Ok(Box::new(Scripted {
                lines: Vec::new(),
                running: true,
                stopped: Arc::new(AtomicBool::new(false)),
            }))
        });
        ui.click(&mut app, "Train");
        let waiting =
            app.note.is_empty() && app.session.is_none() && !launched.load(Ordering::Relaxed);
        assert!(waiting);
        assert!(app.note != MISSING_TOOL);
        pending.store(false, Ordering::Relaxed);
        ui.show(&mut app, Vec::new()).drop_without_applying_deltas();
        let started = launched.load(Ordering::Relaxed)
            && name_ok.load(Ordering::Relaxed)
            && app.session.is_some()
            && app.note != MISSING_TOOL;
        assert!(started);
    }

    fn channel(value: u8) -> f64 {
        let unit = f64::from(value) / 255.0;
        if unit <= 0.04045 {
            unit / 12.92
        } else {
            ((unit + 0.055) / 1.055).powf(2.4)
        }
    }

    fn luminance(color: egui::Color32) -> f64 {
        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }

    fn contrast(fg: egui::Color32, bg: egui::Color32) -> f64 {
        let left = luminance(fg);
        let right = luminance(bg);
        let (lighter, darker) = if left >= right {
            (left, right)
        } else {
            (right, left)
        };
        (lighter + 0.05) / (darker + 0.05)
    }

    fn long_history() -> String {
        r#"[
            {"run_id":"short","status":"completed","model_name":"Alpha","started_at":"2026-05-21T04:54:14","final_loss":0.42,"loss_history":[0.5,0.4]},
            {"run_id":"long","status":"completed","model_name":"qwen2.5-7b-instruct","started_at":"2026-05-21T04:54:14.646724","final_loss":1.234567,"loss_history":[1.2,0.8],"failure_reason":"boom"}
        ]"#
        .to_string()
    }

    fn open_long(name: &str) -> (RunForgeApp, Harness) {
        let dir = scratch(name);
        let folder = dir.join("runs");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("run_history.json"), long_history()).unwrap();
        let mut app = RunForgeApp::open(dir.join("prefs"));
        let chosen = folder.clone();
        app.ask_folder = Box::new(move |_| Some(chosen.clone()));
        let mut ui = Harness::new();
        ui.click(&mut app, "Open folder");
        (app, ui)
    }

    struct Control {
        id: egui::accesskit::NodeId,
        rect: egui::Rect,
    }

    fn controls(output: &egui::FullOutput, needle: &str, exact: bool) -> Vec<Control> {
        let Some(update) = &output.platform_output.accesskit_update else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for (id, node) in &update.nodes {
            if !node.supports_action(egui::accesskit::Action::Click) {
                continue;
            }
            let label = node.label().unwrap_or("");
            let value = node.value().unwrap_or("");
            let hit = if exact {
                label == needle || value == needle
            } else {
                label.contains(needle) || value.contains(needle)
            };
            if !hit {
                continue;
            }
            let Some(bounds) = node.bounds() else {
                continue;
            };
            let width = (bounds.x1 - bounds.x0) as f32;
            let height = (bounds.y1 - bounds.y0) as f32;
            if width <= 0.0 || height <= 0.0 || width * height > 80_000.0 {
                continue;
            }
            found.push(Control {
                id: *id,
                rect: egui::Rect::from_min_max(
                    egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                    egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                ),
            });
        }
        found
    }

    fn node_rects(output: &egui::FullOutput, needle: &str, exact: bool) -> Vec<egui::Rect> {
        let Some(update) = &output.platform_output.accesskit_update else {
            return Vec::new();
        };
        let mut rects = Vec::new();
        for (_, node) in &update.nodes {
            let label = node.label().unwrap_or("");
            let value = node.value().unwrap_or("");
            let hit = if exact {
                label == needle || value == needle
            } else {
                label.contains(needle) || value.contains(needle)
            };
            if !hit {
                continue;
            }
            let Some(bounds) = node.bounds() else {
                continue;
            };
            let width = (bounds.x1 - bounds.x0) as f32;
            let height = (bounds.y1 - bounds.y0) as f32;
            if width <= 0.0 || height <= 0.0 || width * height > 80_000.0 {
                continue;
            }
            rects.push(egui::Rect::from_min_max(
                egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
            ));
        }
        rects
    }

    fn solid(mode: &egui::epaint::ColorMode, color: egui::Color32) -> bool {
        matches!(mode, egui::epaint::ColorMode::Solid(solid) if *solid == color)
    }

    fn shape_has(shape: &egui::Shape, color: egui::Color32) -> bool {
        match shape {
            egui::Shape::Vec(inner) => inner.iter().any(|shape| shape_has(shape, color)),
            egui::Shape::Circle(circle) => circle.fill == color || circle.stroke.color == color,
            egui::Shape::Ellipse(ellipse) => ellipse.fill == color || ellipse.stroke.color == color,
            egui::Shape::LineSegment { stroke, .. } => stroke.color == color,
            egui::Shape::Path(path) => path.fill == color || solid(&path.stroke.color, color),
            egui::Shape::Rect(rect) => rect.fill == color || rect.stroke.color == color,
            egui::Shape::Text(text) => {
                text.fallback_color == color
                    || text.override_text_color == Some(color)
                    || text
                        .galley
                        .job
                        .sections
                        .iter()
                        .any(|section| section.format.color == color)
            }
            egui::Shape::Mesh(mesh) => mesh.vertices.iter().any(|vertex| vertex.color == color),
            egui::Shape::QuadraticBezier(curve) => {
                curve.fill == color || solid(&curve.stroke.color, color)
            }
            egui::Shape::CubicBezier(curve) => {
                curve.fill == color || solid(&curve.stroke.color, color)
            }
            egui::Shape::Noop | egui::Shape::Callback(_) => false,
        }
    }

    fn shape_uses(output: &egui::FullOutput, color: egui::Color32) -> bool {
        output
            .shapes
            .iter()
            .any(|clipped| shape_has(&clipped.shape, color))
    }

    fn text_uses(output: &egui::FullOutput, needle: &str, color: egui::Color32) -> bool {
        fn walk(shape: &egui::Shape, needle: &str, color: egui::Color32) -> bool {
            match shape {
                egui::Shape::Vec(inner) => inner.iter().any(|shape| walk(shape, needle, color)),
                egui::Shape::Text(text) => {
                    let colored = text.fallback_color == color
                        || text.override_text_color == Some(color)
                        || text
                            .galley
                            .job
                            .sections
                            .iter()
                            .any(|section| section.format.color == color);
                    colored && text.galley.text().contains(needle)
                }
                _ => false,
            }
        }
        output
            .shapes
            .iter()
            .any(|clipped| walk(&clipped.shape, needle, color))
    }

    #[test]
    fn theme_inks_clear_their_fills() {
        let dark = ink(true);
        let light = ink(false);
        let panel_dark = egui::Color32::from_gray(27);
        let panel_light = egui::Color32::from_gray(248);
        let plot_dark = egui::Color32::from_gray(10);
        let plot_light = egui::Color32::from_gray(255);
        let dark_ok = dark.note == egui::Color32::from_rgb(0xff, 0xd9, 0x3d)
            && dark.failure == egui::Color32::from_rgb(0xff, 0x8a, 0x80)
            && dark.curve == egui::Color32::from_rgb(0x4e, 0xcd, 0xc4)
            && dark.curve_b == egui::Color32::from_rgb(0xff, 0x6b, 0x6b)
            && contrast(dark.note, panel_dark) >= 4.5
            && contrast(dark.failure, panel_dark) >= 4.5
            && contrast(dark.curve, plot_dark) >= 3.0
            && contrast(dark.curve_b, plot_dark) >= 3.0;
        let light_ok = contrast(light.note, panel_light) >= 4.5
            && contrast(light.failure, panel_light) >= 4.5
            && contrast(light.curve, plot_light) >= 3.0
            && contrast(light.curve_b, plot_light) >= 3.0
            && light.note != dark.note
            && light.failure != dark.failure
            && light.curve != dark.curve
            && light.curve_b != dark.curve_b;
        assert!(dark_ok);
        assert!(light_ok);
    }

    #[test]
    fn the_window_paints_each_themes_inks() {
        let (mut app, mut ui) = open_long("inks");
        let output = ui.show(&mut app, Vec::new());
        let alpha = controls(&output, "Alpha", false);
        let compares = controls(&output, "Compare ", false);
        let paired = alpha.iter().find_map(|label| {
            compares
                .iter()
                .find(|compare| (compare.rect.center().y - label.rect.center().y).abs() < 8.0)
                .map(|compare| compare.id)
        });
        output.drop_without_applying_deltas();
        ui.activate(&mut app, paired.expect("Alpha's Compare button"));
        assert!(app.compare.is_some());
        app.note = "palette note".to_string();
        for dark in [true, false] {
            app.prefs
                .set_theme(if dark { Theme::Dark } else { Theme::Light });
            let colors = ink(dark);
            let output = ui.show(&mut app, Vec::new());
            let painted = text_uses(&output, "palette note", colors.note)
                && text_uses(&output, "boom", colors.failure)
                && shape_uses(&output, colors.curve)
                && shape_uses(&output, colors.curve_b);
            output.drop_without_applying_deltas();
            assert!(painted);
        }
    }

    #[test]
    fn a_long_run_keeps_compare_inside_the_list() {
        let (mut app, mut ui) = open_long("clip");
        let output = ui.show(&mut app, Vec::new());
        let labels = node_rects(&output, "qwen2.5-7b-instruct", false);
        let compares = node_rects(&output, "Compare ", false);
        let row_ok = labels.iter().any(|label| {
            label.right() <= 460.0
                && compares.iter().any(|compare| {
                    (compare.center().y - label.center().y).abs() < 8.0
                        && label.right() <= compare.left() + 4.0
                        && compare.left() > label.left()
                        && compare.right() <= 460.0
                        && compare.width() >= 40.0
                })
        });
        let all_inside = !compares.is_empty()
            && compares.iter().all(|compare| {
                compare.left() >= 0.0 && compare.right() <= 460.0 && compare.width() >= 40.0
            });
        output.drop_without_applying_deltas();
        assert!(row_ok);
        assert!(all_inside);
    }

    #[test]
    fn paths_show_the_home_folder_as_a_tilde() {
        let home = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .unwrap();
        let inside = std::path::Path::new(&home)
            .join("Downloads")
            .join("report.txt");
        let shown = super::home_relative(&inside);
        assert!(shown.starts_with('~'), "{shown}");
        assert!(shown.ends_with("report.txt"));
        assert!(!shown.contains(&home));
        assert_eq!(super::home_relative(std::path::Path::new(&home)), "~");
        let outside = std::path::Path::new("E:/runs/arc");
        assert_eq!(super::home_relative(outside), outside.display().to_string());
    }

    #[test]
    fn a_learned_tool_says_once_and_times() {
        let mut tool = runforge_core::LearnedTool {
            name: "rebound".into(),
            formula: "last / low".into(),
            meaning: "end over low".into(),
            created: "2026-10-06".into(),
            uses: 1,
            boards: vec!["a".into()],
        };
        assert_eq!(
            crate::instrument::tool_line(&tool),
            "rebound = last / low. end over low (provisional, used once)"
        );
        tool.uses = 3;
        tool.boards.push("b".into());
        assert!(crate::instrument::tool_line(&tool).ends_with("(kept, used 3 times)"));
    }

    #[test]
    fn a_finished_session_is_kept_and_drawn_in_the_pane() {
        let dir = scratch("bench-keep");
        let folder = dir.join("runs");
        std::fs::create_dir(&folder).unwrap();
        for (seed, rank, low) in [(1, 16, 0.3), (2, 32, 0.1)] {
            std::fs::write(
                folder.join(format!("run-config-seed{seed}.json")),
                format!(
                    r#"{{"seed": {seed}, "hyperparameters": {{"method": "bf16 LoRA", "lora_r": {rank}}},
                    "saturation_log": {{"loss_curve": [
                        {{"epoch": 0.0, "loss": 4.0, "lr": 0.0001}},
                        {{"epoch": 1.0, "loss": {low}, "lr": 0.0001}},
                        {{"epoch": 2.0, "loss": 0.5, "lr": 0.0}}]}}}}"#
                ),
            )
            .unwrap();
        }
        let prefs = dir.join("prefs");
        let mut app = RunForgeApp::open(prefs.clone());
        let chosen = folder.clone();
        app.ask_folder = Box::new(move |_| Some(chosen.clone()));
        let mut ui = Harness::new();
        ui.click(&mut app, "Open folder");
        let board = app.series.clone().unwrap();

        // A session as the model loop would hand it back.
        let mut bench = runforge_core::Workbench::new(
            runforge_core::bench_board(&board),
            Vec::new(),
            Vec::new(),
            "2026-10-06",
        )
        .knowing(vec!["an earlier run".to_string()]);
        bench.call("measure", &serde_json::json!({"formula": "low"}));
        bench.call(
            "learn_tool",
            &serde_json::json!({"name": "rebound", "formula": "last / low", "meaning": "end over low"}),
        );
        bench.call(
            "propose_hypothesis",
            &serde_json::json!({"knob": "lora_r", "formula": "rebound", "knob_change": "raise", "formula_moves": "down", "why": "A wider adapter settles."}),
        );
        bench.call(
            "finish",
            &serde_json::json!({"note": "The rank pair has one run each, so it stays open."}),
        );
        app.keep_session("qwen3:14b", &bench, "The model finished.");
        assert_eq!(runforge_core::read_tools(&prefs).len(), 1);
        let stored = runforge_core::read_hypotheses(&prefs);
        assert_eq!(stored.len(), 1);
        assert!(
            stored[0]
                .registered_runs
                .contains(&"an earlier run".to_string())
        );
        assert_eq!(app.sidecar_status, "qwen3:14b: The model finished.");

        let output = ui.show(&mut app, Vec::new());
        let texts = Harness::texts(&output);
        assert!(
            texts
                .iter()
                .any(|text| text.starts_with("Last session: 4 calls"))
        );
        assert!(texts.iter().any(|text| text == "Learned tools"));
        assert!(
            texts
                .iter()
                .any(|text| text.contains("rebound = last / low"))
        );
        assert!(
            texts
                .iter()
                .any(|text| text.contains("its words, not a measurement"))
        );
        assert!(
            texts
                .iter()
                .any(|text| text.contains("No checkpoint has judged it yet."))
        );
        output.drop_without_applying_deltas();

        // A note that crossed the fence is dropped and the pane says so.
        let mut dropped = runforge_core::Workbench::new(
            runforge_core::bench_board(&app.series.clone().unwrap()),
            Vec::new(),
            Vec::new(),
            "2026-10-06",
        );
        dropped.call(
            "finish",
            &serde_json::json!({"note": "Rank wins by 3 points."}),
        );
        app.keep_session("qwen3:14b", &dropped, "The model finished.");
        assert!(app.orientation_blocked);
        let output = ui.show(&mut app, Vec::new());
        let texts = Harness::texts(&output);
        assert!(
            texts
                .iter()
                .any(|text| text.contains("Assistant note omitted"))
        );
        output.drop_without_applying_deltas();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn opening_a_folder_retests_the_bench_and_the_formula_box_runs() {
        let dir = scratch("bench-ui");
        let folder = dir.join("runs");
        std::fs::create_dir(&folder).unwrap();
        for (seed, rank, low) in [(1, 16, 0.3), (2, 32, 0.1)] {
            std::fs::write(
                folder.join(format!("run-config-seed{seed}.json")),
                format!(
                    r#"{{"seed": {seed}, "hyperparameters": {{"method": "bf16 LoRA", "lora_r": {rank}}},
                    "saturation_log": {{"loss_curve": [
                        {{"epoch": 0.0, "loss": 4.0, "lr": 0.0001}},
                        {{"epoch": 1.0, "loss": {low}, "lr": 0.0001}},
                        {{"epoch": 2.0, "loss": 0.5, "lr": 0.0}}]}}}}"#
                ),
            )
            .unwrap();
        }
        let prefs = dir.join("prefs");
        let board = runforge_core::load_series_folder(&folder).unwrap();
        let proposal = runforge_core::Proposal {
            knob: "lora_r",
            formula: "low",
            direction: "lower",
            why: "A larger adapter can fit more.",
        };
        let hypothesis = runforge_core::propose(&board, &[], &[], &proposal, "2026-10-01").unwrap();
        runforge_core::write_hypotheses(&prefs, &[hypothesis]).unwrap();
        let mut app = RunForgeApp::open(prefs.clone());
        let chosen = folder.clone();
        app.ask_folder = Box::new(move |_| Some(chosen.clone()));
        let mut ui = Harness::new();
        ui.click(&mut app, "Open folder");
        assert_eq!(runforge_core::read_book(&prefs).since, 1);
        assert_eq!(app.book.since, 1);
        let stored = runforge_core::read_hypotheses(&prefs);
        assert_eq!(stored[0].evaluations.len(), 1);
        assert_eq!(stored[0].state(), Some(&runforge_core::State::Inconclusive));
        let output = ui.show(&mut app, Vec::new());
        let texts = Harness::texts(&output);
        assert!(texts.iter().any(|text| text == "Workbench"));
        assert!(texts.iter().any(|text| text == "Hypotheses on the bench"));
        assert!(
            texts
                .iter()
                .any(|text| text.contains("When LoRA rank goes up, low goes lower."))
        );
        output.drop_without_applying_deltas();
        app.formula = "last / low".to_string();
        ui.click(&mut app, "Run");
        assert!(
            app.formula_lines
                .iter()
                .any(|line| line.starts_with("seed 1: "))
        );
        app.formula = "open('x')".to_string();
        ui.click(&mut app, "Run");
        assert!(app.formula_lines[0].contains("not a measure"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_screen_reader_can_fill_the_formula_box() {
        let dir = scratch("bench-set-value");
        let folder = dir.join("runs");
        std::fs::create_dir(&folder).unwrap();
        for (seed, low) in [(1, 0.3), (2, 0.1)] {
            std::fs::write(
                folder.join(format!("run-config-seed{seed}.json")),
                format!(
                    r#"{{"seed": {seed}, "hyperparameters": {{"method": "bf16 LoRA", "lora_r": 16}},
                    "saturation_log": {{"loss_curve": [
                        {{"epoch": 0.0, "loss": 4.0, "lr": 0.0001}},
                        {{"epoch": 1.0, "loss": {low}, "lr": 0.0001}},
                        {{"epoch": 2.0, "loss": 0.5, "lr": 0.0}}]}}}}"#
                ),
            )
            .unwrap();
        }
        let mut app = RunForgeApp::open(dir.join("prefs"));
        let chosen = folder.clone();
        app.ask_folder = Box::new(move |_| Some(chosen.clone()));
        let mut ui = Harness::new();
        ui.click(&mut app, "Open folder");
        ui.click(&mut app, "Run");
        assert_eq!(app.formula_lines, ["The formula is empty."]);

        let set = egui::accesskit::Action::SetValue;
        ui.put_text(&mut app, "formula", set, "last");
        assert_eq!(app.formula, "last");
        // Typed text lands at the caret, which the whole-value set left at the end.
        let replace = egui::accesskit::Action::ReplaceSelectedText;
        ui.put_text(&mut app, "formula", replace, " / low");
        assert_eq!(app.formula, "last / low");
        ui.click(&mut app, "Run");
        assert!(
            app.formula_lines
                .iter()
                .any(|line| line.starts_with("seed 1: "))
        );

        // A set replaces everything, selection or not.
        ui.put_text(&mut app, "formula", set, "low");
        assert_eq!(app.formula, "low");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_series_folder_draws_the_instrument() {
        let dir = scratch("series-ui");
        let folder = dir.join("runs");
        std::fs::create_dir(&folder).unwrap();
        write_series(&folder);
        let mut app = RunForgeApp::open(dir.join("prefs"));
        let chosen = folder.clone();
        app.ask_folder = Box::new(move |_| Some(chosen.clone()));
        let mut ui = Harness::new();
        ui.click(&mut app, "Open folder");
        assert!(app.history.is_none());
        assert_eq!(app.series.as_ref().map(|board| board.series.len()), Some(1));
        let output = ui.show(&mut app, Vec::new());
        let texts = Harness::texts(&output);
        assert!(texts.iter().any(|text| text.contains("seed 13")));
        assert!(texts.iter().any(|text| text.contains("Sidecar")));
        assert!(texts.iter().any(|text| text.contains("Every sample")));
        assert!(
            texts
                .iter()
                .any(|text| text.contains("lowest sample in each epoch"))
        );
        assert!(texts.iter().all(|text| text != "Train"));
        assert!(texts.iter().any(|text| text.contains("half epoch")));
        assert!(texts.iter().all(|text| !text.contains("Earlier weighings")));
        assert!(texts.iter().any(|text| text.contains("Reference")));
        assert!(texts.iter().any(|text| text.contains("Save report")));
        assert!(texts.iter().any(|text| text.contains("no second run")));
        output.drop_without_applying_deltas();
        let board = app.series.clone().unwrap();
        let stored = recall(&app.prefs_dir, &board).unwrap();
        assert!(stored.contains("seed 13"));
        assert!(!stored.contains("\n\n"));
        let rich = format!("{stored}\n\nmodel: neighborhood refuses the crown");
        remember(&app.prefs_dir, &board, &rich).unwrap();
        ui.click(&mut app, "Open folder");
        let kept = recall(&app.prefs_dir, app.series.as_ref().unwrap()).unwrap();
        assert!(kept.contains("neighborhood refuses the crown"));
        let output = ui.show(&mut app, Vec::new());
        let texts = Harness::texts(&output);
        assert!(
            texts
                .iter()
                .any(|text| text.contains("neighborhood refuses the crown"))
        );
        // The model note and the weighing share one memory file; neither erased the other.
        assert!(texts.iter().any(|text| text == "Earlier weighings"));
        assert!(texts.iter().any(|text| text.contains("first weighed on")));
        output.drop_without_applying_deltas();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn history_wins_over_a_series_file() {
        let dir = scratch("history-wins");
        let folder = dir.join("runs");
        std::fs::create_dir(&folder).unwrap();
        write_history(&folder);
        std::fs::write(
            folder.join("run-config-seed13.json"),
            r#"{"seed":13,"saturation_log":{"loss_curve":[{"epoch":1,"loss":1,"lr":0}]}}"#,
        )
        .unwrap();
        let mut app = RunForgeApp::open(dir.join("prefs"));
        let chosen = folder.clone();
        app.ask_folder = Box::new(move |_| Some(chosen.clone()));
        let mut ui = Harness::new();
        ui.click(&mut app, "Open folder");
        assert!(app.history.is_some());
        assert!(app.series.is_none());
        output_drop(&mut ui, &mut app);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn output_drop(ui: &mut Harness, app: &mut RunForgeApp) {
        ui.show(app, Vec::new()).drop_without_applying_deltas();
    }

    #[test]
    fn launch_inputs_and_compare_buttons_expose_accesskit_semantics() {
        let (_folder, mut app, mut ui) = open_runs("a11y-launch");
        app.find_tool = Box::new(|| ToolAnswer::Pending);
        app.data_file = Some(PathBuf::from("notes.json"));
        ui.click(&mut app, "Train");
        assert!(app.held.is_some());

        let output = ui.show(&mut app, Vec::new());
        let update = output.platform_output.accesskit_update.as_ref().unwrap();
        let label_id_for = |wanted: &str| {
            update
                .nodes
                .iter()
                .find(|(_, node)| {
                    node.role() == egui::accesskit::Role::Label
                        && (node.value() == Some(wanted) || node.label() == Some(wanted))
                })
                .map(|(id, _)| *id)
                .unwrap_or_else(|| panic!("missing label {wanted}"))
        };
        let input_for_label = |label_name: &str| {
            let lid = label_id_for(label_name);
            update
                .nodes
                .iter()
                .find(|(_, node)| {
                    node.role() == egui::accesskit::Role::TextInput
                        && node.labelled_by().contains(&lid)
                        && node.label() == Some(label_name)
                })
                .map(|(id, node)| (*id, node))
                .unwrap_or_else(|| panic!("missing TextInput labelled_by {label_name}"))
        };

        let (model_id, model_node) = input_for_label("Model");
        assert!(model_node.supports_action(egui::accesskit::Action::SetValue));
        assert!(model_node.supports_action(egui::accesskit::Action::ReplaceSelectedText));

        let (steps_id, steps_node) = input_for_label("Steps");
        assert!(steps_node.supports_action(egui::accesskit::Action::SetValue));
        assert!(steps_node.supports_action(egui::accesskit::Action::ReplaceSelectedText));

        let (_output_id, _output_node) = input_for_label("Output folder");

        let compare_labels: Vec<String> = update
            .nodes
            .iter()
            .filter_map(|(_, node)| {
                let label = node.label()?;
                if node.supports_action(egui::accesskit::Action::Click)
                    && label.starts_with("Compare ")
                {
                    Some(label.to_string())
                } else {
                    None
                }
            })
            .collect();
        assert!(compare_labels.contains(&"Compare older".to_string()));
        assert!(compare_labels.contains(&"Compare newer".to_string()));
        output.drop_without_applying_deltas();

        // SetValue + ReplaceSelectedText drive Model and Steps and clear held launches.
        ui.show(
            &mut app,
            vec![Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::SetValue,
                    target_tree: egui::accesskit::TreeId::ROOT,
                    target_node: model_id,
                    data: Some(egui::accesskit::ActionData::Value("qwen".into())),
                },
            )],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.model, "qwen");
        assert!(app.held.is_none());

        ui.show(
            &mut app,
            vec![Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::ReplaceSelectedText,
                    target_tree: egui::accesskit::TreeId::ROOT,
                    target_node: model_id,
                    data: Some(egui::accesskit::ActionData::Value("-3b".into())),
                },
            )],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.model, "qwen-3b");

        ui.show(
            &mut app,
            vec![Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::SetValue,
                    target_tree: egui::accesskit::TreeId::ROOT,
                    target_node: steps_id,
                    data: Some(egui::accesskit::ActionData::Value("24".into())),
                },
            )],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.steps, "24");
    }
}
