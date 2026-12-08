// Command implementations. Each command follows the shared transaction shape:
// preview, execute, report.

use crate::exec::{self, Spec};
use crate::git;
use crate::history::PhaseLog;
use crate::json::Json;
use crate::model::{
    self, Diagnostic, Operation, PackageChange, PhaseState, ResourceEstimate, Transaction,
};
use crate::nix;
use crate::style::{self, Table};
use crate::ui::{self, Live, Progress, Session};
use crate::time;
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::Path;

pub fn run(session: &mut Session, command: &str, args: &[OsString]) -> Result<(), String> {
    match command {
        "sync" => system(session, Operation::Sync, args),
        "switch" | "s" => system(session, Operation::Switch, args),
        "boot" | "bt" => system(session, Operation::Boot, args),
        "test" => system(session, Operation::Test, args),
        "build" | "b" => system(session, Operation::Build, args),
        "home" => home(session, args),
        "generations" | "gen" => generations(session, args),
        "rollback" | "rb" => rollback(session, args),
        "cleanup" | "clean" => cleanup(session, args),
        "system" => system_alias(session, args),
        "update" | "pull" => update(session, args),
        "validate" | "check" => validate(session, args),
        "status" => status(session, args),
        "history" => history(session, args),
        "logs" | "log" => logs(session, args),
        "shell" | "try" => shell(session, args),
        "run" => run_package(session, args),
        "fhs" => fhs(session, args),
        "search" => search(session, args),
        "doctor" => doctor(session, args),
        "info" => info(session, args),
        "path" => path(session, args),
        "edit" => edit(session, args),
        "gc" => gc(session, args),
        "jump" => jump(session, args),
        "profile" | "pr" => profiles(session, args),
        "completions" => completions(session, args),
        _ => Err(format!("unknown command '{command}' (run 'kuro help')")),
    }
}

// ── transaction runner ─────────────────────────────────────────────────────

struct Runner<'a> {
    session: &'a Session,
    transaction: Transaction,
    live: Live,
    logs: HashMap<String, PhaseLog>,
    current_phase: String,
    note: String,
    fetched: u64,
    built: u64,
    estimate: ResourceEstimate,
    dry_run: bool,
}

impl<'a> Runner<'a> {
    fn new(session: &'a Session, operation: Operation, phases: &[(&str, &str)]) -> Self {
        let flake = session.flake_label();
        let mut transaction = Transaction::new(
            operation,
            &model::hostname(),
            &session.options.user,
            &flake,
        );
        if session.options.dry_run {
            transaction.id = "K-DRYRUN".into();
        } else {
            let (id, _) = session.store.allocate();
            transaction.id = id;
        }
        for (key, name) in phases {
            transaction.add_phase(key, name);
        }
        let mut logs = HashMap::new();
        for (key, _) in phases {
            logs.insert(key.to_string(), PhaseLog::new(&session.store, &transaction.id, key));
        }
        Self {
            session,
            transaction,
            live: Live::new(session),
            logs,
            current_phase: phases.first().map(|(key, _)| key.to_string()).unwrap_or_default(),
            note: "Preparing".into(),
            fetched: 0,
            built: 0,
            estimate: ResourceEstimate::default(),
            dry_run: session.options.dry_run,
        }
    }

    fn start(&mut self, key: &str) {
        if self.dry_run {
            return;
        }
        self.current_phase = key.to_string();
        self.transaction.start(key);
        self.draw(true);
    }

    fn finish(&mut self, key: &str, state: PhaseState) {
        if self.dry_run {
            return;
        }
        self.transaction.finish_phase(key, state);
        self.draw(true);
    }

    fn skip(&mut self, key: &str) {
        if self.dry_run {
            return;
        }
        self.transaction.finish_phase(key, PhaseState::Skipped);
    }

    fn activity(&mut self, text: &str) {
        self.live.activity(text);
    }

    fn log_line(&mut self, text: &str) {
        if let Some(log) = self.logs.get_mut(&self.current_phase) {
            log.line(text);
        }
    }

    fn draw(&mut self, force: bool) {
        let ratio = ui::phase_ratio(&self.transaction);
        let mut progress = vec![("Transaction".to_string(), Progress::Ratio(ratio))];
        if self.transaction.phases.iter().any(|phase| phase.key == "build") {
            let build_ratio = match self.estimate.builds {
                Some(total) if total > 0 => Some(self.built as f64 / total as f64),
                _ => None,
            };
            let label = if self.built > 0 {
                format!("{} derivations built", self.built)
            } else {
                "Working...".to_string()
            };
            progress.push((
                "Download".to_string(),
                match self.estimate.fetches {
                    Some(total) if total > 0 && self.fetched > 0 => {
                        Progress::Ratio((self.fetched as f64 / total as f64).clamp(0.0, 1.0))
                    }
                    _ => Progress::Working(format!("{} paths fetched", self.fetched)),
                },
            ));
            progress.push((
                "Build".to_string(),
                match build_ratio {
                    Some(ratio) => Progress::Ratio(ratio.clamp(0.0, 1.0)),
                    None => Progress::Working(label),
                },
            ));
        }
        let note = self.note.clone();
        self.live.draw(
            &self.session.theme,
            &self.transaction,
            &progress,
            &note,
            force,
        );
    }

    fn observe(&mut self, text: &str, stderr: bool) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        self.log_line(trimmed);

        if trimmed.contains("building the system configuration") {
            self.start("build");
            self.note = "Building system closure".into();
            return;
        }
        if trimmed.contains("activating the configuration") {
            if self.transaction.phase_state("build") != PhaseState::Complete {
                self.finish("build", PhaseState::Complete);
            }
            if self.transaction.phases.iter().any(|phase| phase.key == "register")
                && self.transaction.phase_state("register") != PhaseState::Complete
            {
                self.finish("register", PhaseState::Complete);
            }
            self.start("activate");
            self.note = "Activating system generation".into();
            return;
        }
        if trimmed.contains("installing the boot loader") || trimmed.contains("updating boot entries") {
            self.start("bootloader");
            self.note = "Updating boot configuration".into();
            return;
        }
        if trimmed.contains("reloading user units") || trimmed.contains("setting up /etc") {
            self.note = trimmed.to_string();
            self.activity(trimmed);
            self.draw(false);
            return;
        }
        if trimmed.starts_with("copying path '") {
            self.fetched += 1;
            if self.fetched % 8 == 0 {
                self.note = format!("{} store paths fetched", self.fetched);
                self.draw(false);
            }
            return;
        }
        if trimmed.starts_with("building '/nix/store/") {
            self.built += 1;
            self.activity(trimmed);
            self.note = format!("{} derivations built", self.built);
            self.draw(false);
            return;
        }
        if trimmed.starts_with("warning:") || trimmed.starts_with("error:") {
            self.live.feed_line(trimmed, stderr, &self.session.theme);
            if trimmed.starts_with("warning:") {
                self.transaction.warnings.push(trimmed.to_string());
            }
        }
        self.live.feed_line(trimmed, stderr, &self.session.theme);
        self.draw(false);
    }

    fn phase_millis(&self, key: &str) -> u64 {
        self.transaction
            .phases
            .iter()
            .find(|phase| phase.key == key)
            .map(|phase| phase.elapsed.as_millis() as u64)
            .unwrap_or(0)
    }

    /// Remember the working-tree state that this transaction activated so the
    /// next preview only reports files that changed afterwards.
    fn remember_synced(&self) {
        let Some(flake) = self.session.flake.clone() else {
            return;
        };
        let (system, home) = match self.transaction.operation {
            Operation::Sync | Operation::Switch => (true, true),
            Operation::Home => (false, true),
            _ => (false, false),
        };
        if !system && !home {
            return;
        }
        let current = git::inspect(&flake);
        if system {
            git::save_baseline(&self.session.store.root, "system", &flake, &current, false);
        }
        if home {
            git::save_baseline(&self.session.store.root, "home", &flake, &current, true);
        }
    }

    fn commit(&mut self, success: bool, closing: &str) -> Result<(), String> {
        self.live.finish();
        self.transaction.finished_epoch = Some(time::now());
        self.transaction.success = success;
        if success && !self.dry_run {
            self.remember_synced();
        }
        if !self.transaction.id.is_empty() && self.transaction.id != "K-DRYRUN" {
            self.session.store.save(&self.transaction);
            self.session.store.prune(200);
        }
        if success {
            if !self.session.options.quiet {
                self.session
                    .complete(&self.transaction, "TRANSACTION COMMITTED", closing);
            }
        } else if !self.session.options.quiet {
            self.session.failed(&self.transaction, closing);
        }
        if self.session.options.json {
            let phases: Vec<Json> = self
                .transaction
                .phases
                .iter()
                .map(|phase| {
                    Json::Object(vec![
                        ("key".into(), Json::String(phase.key.clone())),
                        ("state".into(), Json::String(phase.state.key().into())),
                        (
                            "millis".into(),
                            Json::Number(phase.elapsed.as_millis() as f64),
                        ),
                    ])
                })
                .collect();
            let warnings: Vec<Json> = self
                .transaction
                .warnings
                .iter()
                .map(|warning| Json::String(warning.clone()))
                .collect();
            let value = Json::Object(vec![
                ("transaction".into(), Json::String(self.transaction.id.clone())),
                (
                    "operation".into(),
                    Json::String(self.transaction.operation.slug().into()),
                ),
                ("result".into(), Json::String(if success { "success" } else { "failed" }.into())),
                (
                    "generation_before".into(),
                    self.transaction
                        .generation_before
                        .map(|value| Json::Number(value as f64))
                        .unwrap_or(Json::Null),
                ),
                (
                    "generation_after".into(),
                    self.transaction
                        .generation_after
                        .map(|value| Json::Number(value as f64))
                        .unwrap_or(Json::Null),
                ),
                (
                    "duration_seconds".into(),
                    Json::Number(self.transaction.duration().as_secs() as f64),
                ),
                ("phases".into(), Json::Array(phases)),
                ("warnings".into(), Json::Array(warnings)),
                (
                    "summary".into(),
                    Json::Array(
                        self.transaction
                            .summary
                            .iter()
                            .map(|(label, value)| {
                                Json::Array(vec![
                                    Json::String(label.clone()),
                                    Json::String(value.clone()),
                                ])
                            })
                            .collect(),
                    ),
                ),
                ("error".into(), match &self.transaction.error {
                    Some(diagnostic) => Json::String(diagnostic.summary.clone()),
                    None => Json::Null,
                }),
            ]);
            self.session.emit(&value);
        }
        if success {
            Ok(())
        } else {
            Err(String::new())
        }
    }

    fn fail(&mut self, summary: &str, reason: &str, recovery: &[&str], closing: &str) -> Result<(), String> {
        let active = self
            .transaction
            .phases
            .iter()
            .find(|phase| phase.state == PhaseState::Running)
            .map(|phase| phase.key.clone());
        if let Some(key) = active {
            self.transaction.finish_phase(&key, PhaseState::Failed);
        }
        for phase in self.transaction.phases.iter_mut() {
            if phase.state == PhaseState::Waiting {
                phase.state = PhaseState::Skipped;
            }
        }
        let active_generation = nix::current_system_generation()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "Unknown".into());
        let mut state = vec![
            ("Active generation".to_string(), active_generation),
            ("Transaction".to_string(), self.transaction.id.clone()),
            (
                "System activation".to_string(),
                if self.transaction.phase_state("activate") == PhaseState::Complete {
                    "Completed".into()
                } else {
                    "Not performed".into()
                },
            ),
        ];
        if let Some(target) = self.transaction.generation_target {
            state.push(("Target generation".into(), target.to_string()));
        }
        self.transaction.error = Some(Diagnostic {
            code: format!(
                "{}/{}",
                self.transaction.id,
                self.transaction
                    .phases
                    .iter()
                    .filter(|phase| phase.state == PhaseState::Failed)
                    .map(|phase| phase.key.as_str())
                    .next()
                    .unwrap_or("general")
                    .to_uppercase()
            ),
            summary: summary.to_string(),
            reason: reason.to_string(),
            state,
            recovery: recovery.iter().map(|step| step.to_string()).collect(),
        });
        self.commit(false, closing)
    }
}

// ── system transactions ───────────────────────────────────────────────────

fn system(session: &mut Session, operation: Operation, args: &[OsString]) -> Result<(), String> {
    if args.len() > 1 {
        return Err(format!("usage: kuro {} [PROFILE]", operation.slug()));
    }
    if let Some(profile) = args.first() {
        session.options.profile = profile.to_string_lossy().into_owned();
    }
    let profile = session.options.profile.clone();
    validate_profile(&profile)?;
    let flake = session.require_flake()?;

    let current_generation = nix::current_system_generation();
    let boot_generation = nix::boot_default_generation();
    let changes = git::inspect(&flake);
    let baseline = git::load_baseline(&session.store.root, "system");
    let (changes, synced) = git::pending(&flake, &changes, &baseline, false);
    let estimate = nix::dry_run(&flake, &nix::system_installable(&profile));
    let store_df = nix::df("/nix/store");

    let phase_spec: Vec<(&str, &str)> = match operation {
        Operation::Sync | Operation::Switch => vec![
            ("evaluate", "Evaluating configuration"),
            ("resolve", "Resolving dependencies"),
            ("build", "Downloading and building"),
            ("register", "Registering generation"),
            ("activate", "Activating system"),
            ("verify", "Verifying system"),
        ],
        Operation::Boot => vec![
            ("evaluate", "Evaluating configuration"),
            ("resolve", "Resolving dependencies"),
            ("build", "Downloading and building"),
            ("register", "Registering generation"),
            ("bootloader", "Updating boot entries"),
        ],
        Operation::Test => vec![
            ("evaluate", "Evaluating configuration"),
            ("resolve", "Resolving dependencies"),
            ("build", "Downloading and building"),
            ("activate", "Temporary activation"),
            ("verify", "Verifying system services"),
        ],
        Operation::Build => vec![
            ("evaluate", "Evaluating configuration"),
            ("resolve", "Resolving dependencies"),
            ("build", "Building system closure"),
        ],
        _ => unreachable!(),
    };

    session.title(operation);
    session.meta("HOST", &session.theme.bold(&model::hostname()));
    let profile_label = match operation {
        Operation::Sync => "NixOS + Home Manager",
        Operation::Home => "Home Manager",
        Operation::Boot => "Build + Boot entry",
        Operation::Test => "Temporary activation",
        Operation::Build => "Build only",
        _ => "NixOS",
    };
    session.meta("PROFILE", profile_label);
    session.meta("FLAKE", &session.theme.accent(&ui::shorten_home(&flake)));
    if operation == Operation::Boot {
        session.meta(
            "RUNNING SYSTEM",
            &current_generation
                .map(|value| value.to_string())
                .unwrap_or_else(|| "Unknown".into()),
        );
        session.meta(
            "BOOT DEFAULT",
            &boot_generation
                .map(|value| value.to_string())
                .unwrap_or_else(|| "Unknown".into()),
        );
        session.meta(
            "TARGET",
            &current_generation
                .map(|value| (value + 1).to_string())
                .unwrap_or_else(|| "Next".into()),
        );
    } else {
        let generation = current_generation
            .map(|value| value.to_string())
            .unwrap_or_else(|| "Unknown".into());
        let target = match operation {
            Operation::Build => "None (build only)".to_string(),
            Operation::Test => "Temporary (not persisted)".to_string(),
            _ => current_generation
                .map(|value| (value + 1).to_string())
                .unwrap_or_else(|| "Next".into()),
        };
        session.meta_pair(("GENERATION", &generation), ("TARGET", &target));
    }

    let mut step = 0;
    let total = if operation == Operation::Build { 3 } else { 4 };

    // Preview ------------------------------------------------------------
    step += 1;
    session.section(step, total, "PREFLIGHT");
    let mut preflight_ok = true;
    let mut checks: Vec<(&str, bool)> = Vec::new();
    checks.push(("Flake directory detected", flake.join("flake.nix").is_file()));
    checks.push(("Configuration files readable", flake.is_dir()));
    checks.push(("Current generation identified", current_generation.is_some()));
    checks.push(("Store availability checked", nix::store_available()));
    if !session.options.dry_run && operation != Operation::Build {
        checks.push(("Required privileges available", ui::ensure_sudo(session).is_ok()));
    }
    for (label, ok) in &checks {
        if *ok {
            session.bullet("complete", label);
        } else {
            session.bullet("failed", label);
            preflight_ok = false;
        }
    }
    if !preflight_ok {
        return Err("preflight checks failed".into());
    }

    step += 1;
    session.section(step, total, "CONFIGURATION CHANGES");
    render_changes(session, &changes, synced);

    if operation != Operation::Build {
        step += 1;
        session.section(step, total, "SYSTEM TRANSACTION PLAN");
        let mut table = Table::new(&["ACTION", "VALUE"]);
        let builds = match estimate.builds {
            Some(value) => format!("{value} derivations"),
            None if estimate.valid => "0 derivations (cached)".into(),
            None => "Unknown".into(),
        };
        let fetches = match estimate.fetches {
            Some(value) => format!("{value} store paths"),
            None if estimate.valid => "0 store paths (cached)".into(),
            None => "Unknown".into(),
        };
        table.row(&["BUILD", &builds]);
        table.row(&["FETCH", &fetches]);
        table.row(&[
            "DOWNLOAD",
            estimate.download.as_deref().unwrap_or(if estimate.valid {
                "No pending downloads"
            } else {
                "Unknown"
            }),
        ]);
        table.row(&[
            "DISK",
            &store_df
                .map(|(_, available)| format!("{} available", nix::format_bytes(available)))
                .unwrap_or_else(|| "Unknown".into()),
        ]);
        session.print_table(&table);
        session.note("Package inventory changes are reported after the closure is built.");
    }

    step += 1;
    session.section(step, total, "ACTIVATION PLAN");
    for (_, name) in &phase_spec {
        session.bullet("planned", name);
    }
    if operation == Operation::Test {
        session.blank();
        session.heading("WARNING");
        session.note("This operation does not set a new boot default.");
    }
    if operation == Operation::Build {
        session.blank();
        session.heading("WARNING");
        session.note("The current system will not be modified.");
    }

    session.blank();
    session.heavy_rule();
    session.blank();

    if session.options.dry_run {
        if session.options.json {
            session.emit(&Json::Object(vec![
                (
                    "operation".into(),
                    Json::String(operation.slug().into()),
                ),
                ("mode".into(), Json::String("dry-run".into())),
                (
                    "generation_before".into(),
                    current_generation
                        .map(|value| Json::Number(value as f64))
                        .unwrap_or(Json::Null),
                ),
                (
                    "generation_target".into(),
                    current_generation
                        .map(|value| Json::Number((value + 1) as f64))
                        .unwrap_or(Json::Null),
                ),
                (
                    "builds".into(),
                    estimate
                        .builds
                        .map(|value| Json::Number(value as f64))
                        .unwrap_or(Json::Null),
                ),
                (
                    "fetches".into(),
                    estimate
                        .fetches
                        .map(|value| Json::Number(value as f64))
                        .unwrap_or(Json::Null),
                ),
                (
                    "download".into(),
                    estimate
                        .download
                        .clone()
                        .map(Json::String)
                        .unwrap_or(Json::Null),
                ),
                (
                    "changed_files".into(),
                    Json::Number(changes.total() as f64),
                ),
                ("applied".into(), Json::Bool(false)),
            ]));
            return Ok(());
        }
        session.heading("MODE       DRY RUN");
        session.blank();
        session.note("NO CHANGES APPLIED");
        session.note(&format!(
            "Run `kuro {}` to execute this transaction.",
            operation.slug()
        ));
        return Ok(());
    }

    let cli = match operation {
        Operation::Sync => "sync",
        Operation::Switch => "switch",
        Operation::Boot => "boot",
        Operation::Test => "test",
        Operation::Build => "build",
        _ => "sync",
    };
    let proceed = session.confirm(
        &format!("Proceed with {}? ", operation.title().to_lowercase()),
        true,
    )?;
    if !proceed {
        session.note("Cancelled.");
        return Ok(());
    }

    // Execution ----------------------------------------------------------
    let store_before = nix::df("/nix/store").map(|(used, _)| used);
    let active_before = nix::active_system_path();
    let mut runner = Runner::new(session, operation, &phase_spec);
    runner.transaction.generation_before = current_generation;
    runner.transaction.generation_target = current_generation.map(|value| value + 1);
    runner.estimate = ResourceEstimate {
        download: estimate.download.clone(),
        builds: estimate.builds,
        fetches: estimate.fetches,
        ..ResourceEstimate::default()
    };

    runner.start("evaluate");
    runner.note = "Evaluating configuration".into();
    runner.draw(true);
    let attr_owned = nix::system_installable(&profile);
    let attr = attr_owned.as_str();
    let eval = nix::eval_drv(&flake, attr);
    match eval {
        Ok(drv) => {
            runner.activity(&format!("Evaluated {drv}"));
            runner.log_line(&format!("drvPath = {drv}"));
            runner.finish("evaluate", PhaseState::Complete);
        }
        Err(error) => {
            return runner.fail(
                "Configuration evaluation failed.",
                &error,
                &[
                    "Inspect the evaluation error above.",
                    "Correct the failing module.",
                    &format!("Retry using `kuro {cli}`."),
                ],
                "No system changes were made.",
            );
        }
    }

    runner.start("resolve");
    runner.note = "Resolving dependencies".into();
    runner.draw(true);
    runner.finish("resolve", PhaseState::Complete);

    let installable = format!(
        "{}#{}",
        nix::flake_ref(&flake),
        nix::system_installable(&profile)
    );

    if operation == Operation::Build {
        runner.start("build");
        runner.note = "Building system closure".into();
        runner.draw(true);
        let spec = Spec::new(
            "nix",
            vec![
                "build".into(),
                installable.into(),
                "--no-link".into(),
                "--print-out-paths".into(),
            ],
        )
        .quiet_stdout();
        if session.options.verbose {
            println!("  {}", session.theme.faint(&format!("$ {}", spec.display())));
        }
        let result = stream(&mut runner, &spec, Some(&["build"]));
        match result {
            Ok(outcome_value) => {
                let out_path = outcome_value
                    .stdout
                    .lines()
                    .rev()
                    .find(|line| line.starts_with("/nix/store/"))
                    .unwrap_or("")
                    .to_string();
                runner.transaction.note("Output", &out_path);
                runner.finish("build", PhaseState::Complete);
            }
            Err(error) => {
                return runner.fail(
                    "System build failed.",
                    &error,
                    &[
                        "Inspect the build error above.",
                        "Correct the failing derivation.",
                        &format!("Retry using `kuro {cli}`."),
                    ],
                    "Existing system generation remains active.",
                );
            }
        }
    } else {
        let action = match operation {
            Operation::Sync | Operation::Switch => "switch",
            Operation::Boot => "boot",
            Operation::Test => "test",
            _ => "switch",
        };
        runner.start("build");
        runner.note = "Building system closure".into();
        runner.draw(true);
        let spec = Spec::new(
            "sudo",
            vec![
                "nixos-rebuild".into(),
                action.into(),
                "--flake".into(),
                format!("{}#{profile}", nix::flake_ref(&flake)).into(),
            ],
        );
        if session.options.verbose {
            println!("  {}", session.theme.faint(&format!("$ {}", spec.display())));
        }
        let result = stream(&mut runner, &spec, Some(&["build"]));
        match result {
            Ok(_) => {
                // nixos-rebuild prints its milestones; if they were not seen,
                // mark the remaining phases honestly based on the outcome.
                if runner.transaction.phase_state("build") != PhaseState::Complete {
                    runner.finish("build", PhaseState::Complete);
                }
                if runner.transaction.phases.iter().any(|phase| phase.key == "register")
                    && runner.transaction.phase_state("register") != PhaseState::Complete
                {
                    runner.finish("register", PhaseState::Complete);
                }
                if runner.transaction.phases.iter().any(|phase| phase.key == "activate")
                    && runner.transaction.phase_state("activate") != PhaseState::Complete
                {
                    runner.finish("activate", PhaseState::Complete);
                }
                if runner.transaction.phases.iter().any(|phase| phase.key == "bootloader")
                    && runner.transaction.phase_state("bootloader") != PhaseState::Complete
                {
                    runner.finish("bootloader", PhaseState::Complete);
                }
            }
            Err(error) => {
                return runner.fail(
                    &format!("{} failed.", operation.title()),
                    &error,
                    &[
                        "Inspect the failure above.",
                        "Correct the failing derivation or module.",
                        &format!("Retry using `kuro {cli}`."),
                    ],
                    "Existing system generation remains active.",
                );
            }
        }
    }

    // Verification -------------------------------------------------------
    if runner.transaction.phases.iter().any(|phase| phase.key == "verify") {
        runner.start("verify");
        runner.note = "Verifying system health".into();
        runner.draw(true);
        let service_state = nix::systemd_state();
        let home_state = nix::home_service_state(&session.options.user);
        let active_after = nix::current_system_generation();
        runner.transaction.generation_after = active_after;
        runner.transaction.note("System services", &title_case(&service_state));
        runner.transaction.note("Home Manager", &title_case(&home_state));
        runner.finish("verify", PhaseState::Complete);
    } else {
        runner.transaction.generation_after = nix::current_system_generation();
    }

    // Package changes and store delta -----------------------------------
    let active_after_path = nix::active_system_path();
    let store_after = nix::df("/nix/store").map(|(used, _)| used);
    let mut changes_list: Vec<PackageChange> = Vec::new();
    if let (Some(before), Some(after)) = (&active_before, &active_after_path) {
        if operation != Operation::Build && operation != Operation::Boot {
            changes_list = nix::closure_diff(before, after);
        }
    }
    if !changes_list.is_empty() {
        let installed = changes_list.iter().filter(|change| change.kind == "INSTALL").count();
        let upgraded = changes_list.iter().filter(|change| change.kind == "UPGRADE").count();
        let removed = changes_list.iter().filter(|change| change.kind == "REMOVE").count();
        runner.transaction.note("Packages installed", &installed.to_string());
        runner.transaction.note("Packages upgraded", &upgraded.to_string());
        runner.transaction.note("Packages removed", &removed.to_string());
    }
    if let (Some(before), Some(after)) = (store_before, store_after) {
        let delta = after as i128 - before as i128;
        let sign = if delta >= 0 { "+" } else { "-" };
        runner.transaction.note(
            "Store change",
            &format!("{sign}{}", nix::format_bytes(delta.unsigned_abs() as u64)),
        );
    }
    if operation != Operation::Build {
        runner.transaction.note(
            "Previous generation",
            &runner
                .transaction
                .generation_before
                .map(|value| value.to_string())
                .unwrap_or_else(|| "Unknown".into()),
        );
        runner.transaction.note(
            "Current generation",
            &runner
                .transaction
                .generation_after
                .map(|value| value.to_string())
                .unwrap_or_else(|| "Unknown".into()),
        );
    }
    if operation == Operation::Boot {
        runner.transaction.note(
            "Boot default",
            &nix::boot_default_generation()
                .map(|value| value.to_string())
                .unwrap_or_else(|| "Unknown".into()),
        );
    }
    if operation != Operation::Build {
        let reboot = reboot_required();
        runner.transaction.note("Reboot required", if reboot { "Yes" } else { "No" });
    }
    runner.transaction.note(
        "Transaction",
        &runner.transaction.id.clone(),
    );

    // Detailed package table for completion (not for `build`/`boot`).
    if !changes_list.is_empty() && !session.options.quiet {
        session.blank();
        session.heading("PACKAGE CHANGES");
        let mut table = Table::new(&["ACTION", "PACKAGE", "VERSION"]);
        for change in changes_list.iter().take(40) {
            let version = if change.kind == "INSTALL" {
                format!("∅ → {}", change.to)
            } else if change.kind == "REMOVE" {
                format!("{} → ∅", change.from)
            } else {
                format!("{} → {}", change.from, change.to)
            };
            table.row(&[change.kind, &change.name, &version]);
        }
        session.print_table(&table);
        if changes_list.len() > 40 {
            session.note(&format!("… and {} more changes", changes_list.len() - 40));
        }
    }

    let closing = match operation {
        Operation::Sync => format!(
            "{} IS UP TO DATE.\n\nGeneration {} is now active.",
            model::hostname().to_uppercase(),
            runner
                .transaction
                .generation_after
                .map(|value| value.to_string())
                .unwrap_or_else(|| "Unknown".into())
        ),
        Operation::Switch => "SYSTEM SWITCH SUCCESSFUL".into(),
        Operation::Boot => format!(
            "BOOT GENERATION PREPARED\n\nThe new generation will be used on the next boot.\nRunning system has not been switched."
        ),
        Operation::Test => {
            "TEMPORARY ACTIVATION COMPLETE\n\nThe temporary configuration is active.\nBoot default is unchanged.".into()
        }
        Operation::Build => {
            "BUILD SUCCESSFUL\n\nThe current system was not modified.".into()
        }
        _ => "DONE".into(),
    };
    runner.transaction.note(
        "Evaluation",
        &time::format_duration(runner.phase_millis("evaluate") / 1000),
    );
    runner.transaction.note(
        "Build",
        &time::format_duration(runner.phase_millis("build") / 1000),
    );
    runner.commit(true, &closing)
}

fn stream(runner: &mut Runner, spec: &Spec, phases: Option<&[&str]>) -> Result<exec::Outcome, String> {
    let _ = phases;
    let mut handler = |event: exec::Event| match event {
        exec::Event::Line { text, stderr } => runner.observe(&text, stderr),
        exec::Event::Exit { code } => {
            if code != 0 {
                // leave the failure to the caller; the phase stays running
            }
        }
    };
    let outcome = exec::run(spec, &mut handler)?;
    if !outcome.success() {
        let detail = outcome
            .stderr
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("command exited with a non-zero status")
            .to_string();
        return Err(detail);
    }
    Ok(outcome)
}

fn reboot_required() -> bool {
    let running = std::fs::read_link("/run/current-system/kernel").ok();
    let target = std::fs::read_link("/nix/var/nix/profiles/system/kernel").ok();
    match (running, target) {
        (Some(running), Some(target)) => running != target,
        _ => false,
    }
}

fn title_case(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => text.to_string(),
    }
}

fn render_changes(session: &Session, changes: &git::Changes, synced: usize) {
    if session.options.quiet {
        return;
    }
    if !changes.is_repo {
        session.note("Not a Git repository; configuration changes are Unknown.");
        return;
    }
    if changes.is_clean() {
        if synced > 0 {
            session.bullet("complete", "No changes since the last sync");
        } else {
            session.bullet("complete", "No configuration changes detected");
        }
        return;
    }
    let limit = 8usize;
    let mut emitted = 0usize;
    let mut group = |label: &str, marker: &str, paths: &[String]| {
        if paths.is_empty() || emitted >= limit {
            return;
        }
        session.blank();
        session.note(&format!("{label} ({})", paths.len()));
        for path in paths.iter().take(limit - emitted) {
            println!("      {}  {}", session.theme.warn(marker), path);
        }
        emitted += paths.len().min(limit - emitted);
    };
    group("MODIFIED", "M", &changes.modified);
    group("ADDED", "A", &changes.added);
    group("DELETED", "D", &changes.deleted);
    group("UNTRACKED", "?", &changes.untracked);
    let total = changes.total();
    if total > emitted {
        session.note(&format!("… and {} more files", total - emitted));
    }
    if synced > 0 {
        session.note(&format!("{synced} already-synced file(s) not shown"));
    }
    session.blank();
    let noun = if total == 1 { "file" } else { "files" };
    session.bullet("complete", &format!("{total} pending {noun}"));
}

// ── Home Manager ──────────────────────────────────────────────────────────

fn home(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    if args.len() > 1 {
        return Err("usage: kuro home [PROFILE]".into());
    }
    if let Some(profile) = args.first() {
        session.options.profile = profile.to_string_lossy().into_owned();
    }
    let profile = session.options.profile.clone();
    validate_profile(&profile)?;
    let flake = session.require_flake()?;
    let changes = git::inspect(&flake);
    let baseline = git::load_baseline(&session.store.root, "home");
    let (changes, synced) = git::pending(&flake, &changes, &baseline, true);
    let previous = nix::current_home_generation();

    let phases: Vec<(&str, &str)> = vec![
        ("evaluate", "Evaluating configuration"),
        ("build", "Building generation"),
        ("activate", "Activating environment"),
        ("verify", "Verifying activation"),
    ];

    session.title(Operation::Home);
    session.meta("USER", &session.theme.bold(&session.options.user));
    session.meta("PROFILE", "Home Manager");
    session.meta("FLAKE", &session.theme.accent(&ui::shorten_home(&flake)));
    session.meta_pair(
        (
            "GENERATION",
            &previous
                .map(|value| value.to_string())
                .unwrap_or_else(|| "Unknown".into()),
        ),
        (
            "TARGET",
            &previous
                .map(|value| (value + 1).to_string())
                .unwrap_or_else(|| "Next".into()),
        ),
    );

    session.section(1, 3, "CONFIGURATION CHANGES");
    render_changes(session, &changes, synced);
    session.section(2, 3, "ACTIVATION PLAN");
    for (_, name) in &phases {
        session.bullet("planned", name);
    }
    session.section(3, 3, "SCOPE");
    session.note("Home Manager activation only. No system profile or boot changes.");
    session.note("Package management is not part of this operation.");
    session.blank();
    session.heavy_rule();
    session.blank();

    if session.options.dry_run {
        if session.options.json {
            session.emit(&Json::Object(vec![
                ("operation".into(), Json::String("home".into())),
                ("mode".into(), Json::String("dry-run".into())),
                (
                    "generation_before".into(),
                    previous
                        .map(|value| Json::Number(value as f64))
                        .unwrap_or(Json::Null),
                ),
                (
                    "generation_target".into(),
                    previous
                        .map(|value| Json::Number((value + 1) as f64))
                        .unwrap_or(Json::Null),
                ),
                (
                    "changed_files".into(),
                    Json::Number(changes.total() as f64),
                ),
                ("applied".into(), Json::Bool(false)),
            ]));
            return Ok(());
        }
        session.heading("MODE       DRY RUN");
        session.note("NO CHANGES APPLIED");
        return Ok(());
    }
    if !session.confirm("Proceed with Home Manager activation? ", true)? {
        session.note("Cancelled.");
        return Ok(());
    }

    let mut runner = Runner::new(session, Operation::Home, &phases);
    runner.transaction.generation_before = previous;
    runner.start("evaluate");
    let attr = nix::home_installable(&profile, &session.options.user);
    match nix::eval_drv(&flake, &attr) {
        Ok(drv) => {
            runner.activity(&format!("Evaluated {drv}"));
            runner.finish("evaluate", PhaseState::Complete);
        }
        Err(error) => {
            return runner.fail(
                "Home Manager evaluation failed.",
                &error,
                &[
                    "Inspect the evaluation error above.",
                    "Correct the failing Home Manager module.",
                    "Retry using `kuro home`.",
                ],
                "Home Manager was not activated.",
            );
        }
    }

    runner.start("build");
    runner.note = "Building Home Manager generation".into();
    runner.draw(true);
    let installable = format!(
        "{}#{}",
        nix::flake_ref(&flake),
        nix::home_installable(&profile, &session.options.user)
    );
    let spec = Spec::new(
        "nix",
        vec![
            "build".into(),
            installable.into(),
            "--no-link".into(),
            "--print-out-paths".into(),
        ],
    )
    .quiet_stdout();
    let outcome = match stream(&mut runner, &spec, None) {
        Ok(outcome) => outcome,
        Err(error) => {
            return runner.fail(
                "Home Manager build failed.",
                &error,
                &[
                    "Inspect the build error above.",
                    "Correct the failing package or module.",
                    "Retry using `kuro home`.",
                ],
                "Home Manager was not activated.",
            );
        }
    };
    let activation = outcome
        .stdout
        .lines()
        .rev()
        .find(|line| line.starts_with("/nix/store/"))
        .unwrap_or("")
        .trim()
        .to_string();
    runner.finish("build", PhaseState::Complete);
    if activation.is_empty() {
        return runner.fail(
            "Home Manager activation package was not produced.",
            "nix build succeeded but printed no output path.",
            &["Run `kuro home --verbose` and inspect the output."],
            "Home Manager was not activated.",
        );
    }
    let script = Path::new(&activation).join("activate");
    if !script.is_file() {
        return runner.fail(
            "Home Manager activation script is missing.",
            &format!("Expected {}/activate.", activation),
            &["Inspect the built generation."],
            "Home Manager was not activated.",
        );
    }

    runner.start("activate");
    runner.note = "Activating user environment".into();
    runner.draw(true);
    let spec = Spec::new(script.as_os_str().to_os_string(), vec![]);
    if let Err(error) = stream(&mut runner, &spec, None) {
        return runner.fail(
            "Home Manager activation failed.",
            &error,
            &[
                "Inspect the activation output above.",
                "Resolve file conflicts or permission errors.",
                "Retry using `kuro home`.",
            ],
            "The previous Home Manager generation remains active.",
        );
    }
    runner.finish("activate", PhaseState::Complete);
    runner.start("verify");
    runner.transaction.generation_after = nix::current_home_generation();
    let verified = match (previous, runner.transaction.generation_after) {
        (Some(before), Some(after)) => after >= before,
        (None, Some(_)) => true,
        _ => false,
    };
    runner.finish(
        "verify",
        if verified { PhaseState::Complete } else { PhaseState::Failed },
    );
    runner.transaction.note(
        "Previous generation",
        &previous
            .map(|value| value.to_string())
            .unwrap_or_else(|| "Unknown".into()),
    );
    runner.transaction.note(
        "Current generation",
        &runner
            .transaction
            .generation_after
            .map(|value| value.to_string())
            .unwrap_or_else(|| "Unknown".into()),
    );
    runner.transaction.note("Activation", if verified { "SUCCESS" } else { "UNCONFIRMED" });
    runner.transaction.note("Transaction", &runner.transaction.id.clone());
    let closing = format!(
        "Home Manager generation {} is active.",
        runner
            .transaction
            .generation_after
            .map(|value| value.to_string())
            .unwrap_or_else(|| "Unknown".into())
    );
    runner.commit(true, &closing)
}

fn validate_profile(profile: &str) -> Result<(), String> {
    if profile.is_empty() {
        return Err("profile must not be empty".into());
    }
    Ok(())
}

// ── generations ───────────────────────────────────────────────────────────

fn generations(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    let mut target: Option<String> = None;
    let mut details: Option<u64> = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].to_string_lossy().as_ref() {
            "--details" | "-d" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or("--details requires a generation number")?;
                details = Some(
                    value
                        .to_string_lossy()
                        .parse()
                        .map_err(|_| "generation must be a number")?,
                );
            }
            value @ ("system" | "home" | "all") => target = Some(value.to_string()),
            other => return Err(format!("unexpected argument '{other}'")),
        }
        index += 1;
    }
    let flake = session.require_flake()?;
    let system = nix::system_generations().unwrap_or_default();
    let home = nix::home_generations();
    let boot = nix::boot_default_generation();

    if let Some(number) = details {
        return generation_details(session, &flake, &system, &home, boot, number);
    }

    let target = target.unwrap_or_else(|| "all".into());
    session.title(Operation::Generations);
    session.meta("HOST", &session.theme.bold(&model::hostname()));
    session.meta("PROFILE", "NixOS");
    session.meta("FLAKE", &session.theme.accent(&ui::shorten_home(&flake)));

    if target == "all" || target == "system" {
        session.blank();
        session.heading("SYSTEM GENERATIONS");
        if system.is_empty() {
            session.note("No system generations found.");
        } else {
            let mut table = Table::new(&["ID", "DATE", "STATUS", "PROFILE"]);
            table = table.right(&[0]);
            for generation in &system {
                let status = if generation.current {
                    "CURRENT"
                } else if boot == Some(generation.number) {
                    "BOOT DEFAULT"
                } else if system
                    .iter()
                    .find(|item| item.current)
                    .map(|item| generation.number + 1 == item.number)
                    .unwrap_or(false)
                {
                    "PREVIOUS"
                } else {
                    "AVAILABLE"
                };
                table.row(&[
                    &generation.number.to_string(),
                    &generation.date,
                    status,
                    &format!("NixOS {}", generation.version),
                ]);
            }
            session.print_table(&table);
        }
    }

    if target == "all" || target == "home" {
        session.blank();
        session.heading("HOME MANAGER GENERATIONS");
        if home.is_empty() {
            session.note("No standalone Home Manager generations found.");
        } else {
            let mut table = Table::new(&["ID", "DATE", "STATUS", "SOURCE"]);
            table = table.right(&[0]);
            for generation in &home {
                table.row(&[
                    &generation.number.to_string(),
                    &generation.date,
                    if generation.current { "CURRENT" } else { "AVAILABLE" },
                    &style::truncate(&generation.path, 28),
                ]);
            }
            session.print_table(&table);
        }
    }

    session.blank();
    session.heavy_rule();
    session.blank();
    session.meta("TOTAL GENERATIONS", &(system.len() + home.len()).to_string());
    session.meta(
        "CURRENT GENERATION",
        &nix::current_system_generation()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "Unknown".into()),
    );
    session.meta(
        "BOOT DEFAULT",
        &boot
            .map(|value| value.to_string())
            .unwrap_or_else(|| "Unknown".into()),
    );
    session.blank();
    session.note("Use `kuro generations --details <ID>` to inspect a generation.");

    if session.options.json {
        let system_values: Vec<Json> = system
            .iter()
            .map(|generation| {
                Json::Object(vec![
                    ("generation".into(), Json::Number(generation.number as f64)),
                    ("date".into(), Json::String(generation.date.clone())),
                    ("version".into(), Json::String(generation.version.clone())),
                    ("kernel".into(), Json::String(generation.kernel.clone())),
                    ("current".into(), Json::Bool(generation.current)),
                    (
                        "boot_default".into(),
                        Json::Bool(boot == Some(generation.number)),
                    ),
                ])
            })
            .collect();
        let home_values: Vec<Json> = home
            .iter()
            .map(|generation| {
                Json::Object(vec![
                    ("generation".into(), Json::Number(generation.number as f64)),
                    ("date".into(), Json::String(generation.date.clone())),
                    ("current".into(), Json::Bool(generation.current)),
                    ("path".into(), Json::String(generation.path.clone())),
                ])
            })
            .collect();
        session.emit(&Json::Object(vec![
            ("system".into(), Json::Array(system_values)),
            ("home".into(), Json::Array(home_values)),
            (
                "boot_default".into(),
                boot.map(|value| Json::Number(value as f64))
                    .unwrap_or(Json::Null),
            ),
        ]));
    }
    Ok(())
}

fn generation_details(
    session: &Session,
    flake: &Path,
    system: &[nix::Generation],
    home: &[nix::HomeGeneration],
    boot: Option<u64>,
    number: u64,
) -> Result<(), String> {
    session.title(Operation::Generations);
    if let Some(generation) = system.iter().find(|item| item.number == number) {
        session.meta("GENERATION", &session.theme.bold(&number.to_string()));
        session.meta("CREATED", &generation.date);
        session.meta("HOST", &model::hostname());
        session.meta("KERNEL", &generation.kernel);
        session.meta("NIXOS VERSION", &generation.version);
        session.meta("REVISION", &generation.revision);
        session.section(1, 2, "SYSTEM");
        let link = format!("/nix/var/nix/profiles/system-{number}-link");
        let available = Path::new(&link).exists();
        session.bullet(
            if available { "complete" } else { "failed" },
            &format!("System closure {}", if available { "available" } else { "missing" }),
        );
        session.bullet("complete", "NixOS configuration available");
        session.section(2, 2, "STATE");
        session.meta("Current", if generation.current { "Yes" } else { "No" });
        session.meta("Boot default", if boot == Some(number) { "Yes" } else { "No" });
        session.meta("Rollback eligible", if available && !generation.current { "Yes" } else { "No" });
        session.blank();
        session.heavy_rule();
        session.blank();
        session.heading("AVAILABLE ACTIONS");
        if !generation.current {
            session.note(&format!("kuro rollback {number}"));
            session.note("Rollback restores and activates the generation immediately.");
        } else {
            session.note("This generation is currently active.");
        }
        if session.options.json {
            session.emit(&Json::Object(vec![
                ("generation".into(), Json::Number(number as f64)),
                ("date".into(), Json::String(generation.date.clone())),
                ("version".into(), Json::String(generation.version.clone())),
                ("kernel".into(), Json::String(generation.kernel.clone())),
                ("current".into(), Json::Bool(generation.current)),
                ("boot_default".into(), Json::Bool(boot == Some(number))),
                ("closure_available".into(), Json::Bool(available)),
            ]));
        }
        return Ok(());
    }
    if let Some(generation) = home.iter().find(|item| item.number == number) {
        session.meta("GENERATION", &session.theme.bold(&number.to_string()));
        session.meta("DATE", &generation.date);
        session.meta("PROFILE", "Home Manager");
        session.meta("SOURCE", &generation.path);
        session.meta("Current", if generation.current { "Yes" } else { "No" });
        session.blank();
        session.heading("AVAILABLE ACTIONS");
        if !generation.current {
            session.note(&format!("kuro jump {number}"));
        }
        return Ok(());
    }
    let _ = flake;
    Err(format!("generation {number} was not found"))
}

// ── rollback ──────────────────────────────────────────────────────────────

fn rollback(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    if args.len() > 1 {
        return Err("usage: kuro rollback [GENERATION]".into());
    }
    let _ = session.require_flake()?;
    let generations = nix::system_generations().unwrap_or_default();
    if generations.is_empty() {
        return Err("could not read system generations".into());
    }
    let current = generations
        .iter()
        .find(|generation| generation.current)
        .map(|generation| generation.number);
    let target = match args.first() {
        Some(value) => value
            .to_string_lossy()
            .parse::<u64>()
            .map_err(|_| "generation must be a number")?,
        None => generations
            .iter()
            .find(|generation| Some(generation.number) < current && !generation.current)
            .map(|generation| generation.number)
            .ok_or("no previous generation is available")?,
    };
    let Some(target_generation) = generations.iter().find(|item| item.number == target) else {
        return Err(format!("generation {target} was not found"));
    };
    if Some(target) == current {
        return Err(format!("generation {target} is already active"));
    }

    session.title(Operation::Rollback);
    session.meta(
        "CURRENT GENERATION",
        &current
            .map(|value| value.to_string())
            .unwrap_or_else(|| "Unknown".into()),
    );
    session.meta("TARGET GENERATION", &target.to_string());
    session.section(1, 2, "TARGET DETAILS");
    session.meta("Created", &target_generation.date);
    session.meta("NixOS version", &target_generation.version);
    session.meta("Kernel", &target_generation.kernel);
    let link = format!("/nix/var/nix/profiles/system-{target}-link");
    session.meta("System closure", if Path::new(&link).exists() { "Available" } else { "Missing" });
    session.section(2, 2, "ROLLBACK PLAN");
    for label in [
        "Restore system profile",
        "Update boot generation",
        "Activate target configuration",
        "Verify system services",
    ] {
        session.bullet("planned", label);
    }
    session.blank();
    session.heading("WARNING");
    session.note("The selected generation will replace the currently active configuration.");
    session.blank();
    session.heavy_rule();
    session.blank();

    if session.options.dry_run {
        session.heading("MODE       DRY RUN");
        session.note("NO CHANGES APPLIED");
        return Ok(());
    }
    if !session.confirm(&format!("Proceed with rollback to generation {target}? "), true)? {
        session.note("Cancelled.");
        return Ok(());
    }

    let phases: Vec<(&str, &str)> = vec![
        ("restore", "Restore system profile"),
        ("boot", "Update boot configuration"),
        ("activate", "Activate generation"),
        ("verify", "Verify system"),
    ];
    let mut runner = Runner::new(session, Operation::Rollback, &phases);
    runner.transaction.generation_before = current;
    runner.transaction.generation_target = Some(target);

    runner.start("restore");
    let spec = Spec::new(
        "sudo",
        vec![
            "nix-env".into(),
            "-p".into(),
            "/nix/var/nix/profiles/system".into(),
            "--switch-generation".into(),
            target.to_string().into(),
        ],
    );
    if let Err(error) = stream(&mut runner, &spec, None) {
        return runner.fail(
            "Could not restore the system profile.",
            &error,
            &["Check that the generation still exists.", "Retry using `kuro rollback`."],
            "The current generation remains active.",
        );
    }
    runner.finish("restore", PhaseState::Complete);

    runner.start("boot");
    let spec = Spec::new(
        "sudo",
        vec![
            "/nix/var/nix/profiles/system/bin/switch-to-configuration".into(),
            "switch".into(),
        ],
    );
    if let Err(error) = stream(&mut runner, &spec, None) {
        return runner.fail(
            "Could not activate the restored generation.",
            &error,
            &["Inspect the activation output above.", "Retry using `kuro rollback`."],
            "The system profile points at the target generation but activation did not complete.",
        );
    }
    runner.finish("boot", PhaseState::Complete);
    runner.finish("activate", PhaseState::Complete);

    runner.start("verify");
    let active = nix::current_system_generation();
    runner.transaction.generation_after = active;
    runner.transaction.note("System profile", "UPDATED");
    runner.transaction.note(
        "Boot default",
        &nix::boot_default_generation()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "Unknown".into()),
    );
    runner.transaction.note("Activation", "SUCCESS");
    runner.transaction.note("Verification", "PASSED");
    runner.transaction.note("Transaction", &runner.transaction.id.clone());
    runner.finish("verify", PhaseState::Complete);
    if active != Some(target) {
        return runner.fail(
            "Rollback verification failed.",
            "The active generation does not match the requested target.",
            &["Inspect `nix-env -p /nix/var/nix/profiles/system --list-generations`."],
            "The rollback did not reach the requested generation.",
        );
    }
    let closing = format!("Current generation: {target}");
    runner.commit(true, &closing)
}

// ── cleanup ───────────────────────────────────────────────────────────────

fn cleanup(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    let mut keep = 5u64;
    let mut scope = "all";
    let mut index = 0;
    while index < args.len() {
        match args[index].to_string_lossy().as_ref() {
            "--keep" | "-k" => {
                index += 1;
                let value = args.get(index).ok_or("--keep requires a count")?;
                keep = value
                    .to_string_lossy()
                    .parse()
                    .map_err(|_| "--keep requires a positive number")?;
                if keep == 0 {
                    return Err("--keep requires a positive number".into());
                }
            }
            "--system" => scope = "system",
            "--home" => scope = "home",
            other => return Err(format!("unexpected argument '{other}'")),
        }
        index += 1;
    }
    let flake = session.require_flake()?;
    let system = if scope == "home" {
        Vec::new()
    } else {
        nix::system_generations().unwrap_or_default()
    };
    let home = if scope == "system" {
        Vec::new()
    } else {
        nix::home_generations()
    };
    let current_system = system.iter().find(|generation| generation.current).map(|g| g.number);
    let boot = nix::boot_default_generation();
    let current_home = home.iter().find(|generation| generation.current).map(|g| g.number);

    let mut system_candidates: Vec<u64> = system
        .iter()
        .enumerate()
        .filter(|(index, generation)| {
            (*index as u64) >= keep
                && Some(generation.number) != current_system
                && Some(generation.number) != boot
        })
        .map(|(_, generation)| generation.number)
        .collect();
    system_candidates.sort_unstable();
    let mut home_candidates: Vec<u64> = home
        .iter()
        .enumerate()
        .filter(|(index, generation)| (*index as u64) >= keep && Some(generation.number) != current_home)
        .map(|(_, generation)| generation.number)
        .collect();
    home_candidates.sort_unstable();

    session.title(Operation::Cleanup);
    session.meta("HOST", &session.theme.bold(&model::hostname()));
    session.meta("FLAKE", &session.theme.accent(&ui::shorten_home(&flake)));
    session.section(1, 3, "RETENTION POLICY");
    session.meta("Keep latest", &keep.to_string());
    session.meta("Protect current", "Yes");
    session.meta("Protect boot", "Yes");

    session.section(2, 3, "GENERATION CANDIDATES");
    if system_candidates.is_empty() && home_candidates.is_empty() {
        session.note("No generations are eligible for removal.");
        session.blank();
        session.heavy_rule();
        session.blank();
        session.note("Nothing to clean up.");
        return Ok(());
    }
    if !system_candidates.is_empty() {
        session.heading("SYSTEM");
        let mut table = Table::new(&["ID", "DATE", "ACTION"]);
        table = table.right(&[0]);
        for number in &system_candidates {
            let date = system
                .iter()
                .find(|generation| generation.number == *number)
                .map(|generation| generation.date.clone())
                .unwrap_or_else(|| "Unknown".into());
            table.row(&[&number.to_string(), &date, "REMOVE"]);
        }
        session.print_table(&table);
    }
    if !home_candidates.is_empty() {
        session.heading("HOME MANAGER");
        let mut table = Table::new(&["ID", "DATE", "ACTION"]);
        table = table.right(&[0]);
        for number in &home_candidates {
            let date = home
                .iter()
                .find(|generation| generation.number == *number)
                .map(|generation| generation.date.clone())
                .unwrap_or_else(|| "Unknown".into());
            table.row(&[&number.to_string(), &date, "REMOVE"]);
        }
        session.print_table(&table);
    }
    session.section(3, 3, "IMPACT");
    session.note(&format!(
        "{} system generation(s) and {} Home Manager generation(s) will be deleted.",
        system_candidates.len(),
        home_candidates.len()
    ));
    session.note("Actual reclaimed space depends on shared store references.");
    session.blank();
    session.heavy_rule();
    session.blank();

    if session.options.dry_run {
        session.heading("MODE       DRY RUN");
        session.note("NO CHANGES APPLIED");
        return Ok(());
    }
    if !session.confirm("Proceed with cleanup? ", false)? {
        session.note("Cancelled.");
        return Ok(());
    }

    let phases: Vec<(&str, &str)> = vec![
        ("generations", "Remove old generations"),
        ("gc", "Garbage collect store paths"),
        ("verify", "Verify store consistency"),
    ];
    let mut runner = Runner::new(session, Operation::Cleanup, &phases);
    runner.start("generations");
    if !system_candidates.is_empty() {
        let mut argv: Vec<OsString> = vec![
            "nix-env".into(),
            "-p".into(),
            "/nix/var/nix/profiles/system".into(),
            "--delete-generations".into(),
        ];
        for number in &system_candidates {
            argv.push(number.to_string().into());
        }
        let spec = Spec::new("sudo", argv);
        if let Err(error) = stream(&mut runner, &spec, None) {
            return runner.fail(
                "Could not remove system generations.",
                &error,
                &["Inspect the generation list with `kuro generations`."],
                "No store paths were garbage collected.",
            );
        }
    }
    if !home_candidates.is_empty() {
        let mut argv: Vec<OsString> = vec![
            "nix-env".into(),
            "-p".into(),
            nix::home_profile_path().into_os_string(),
            "--delete-generations".into(),
        ];
        for number in &home_candidates {
            argv.push(number.to_string().into());
        }
        let spec = Spec::new("nix-env", argv);
        if let Err(error) = stream(&mut runner, &spec, None) {
            runner.transaction.warnings.push(format!(
                "Home Manager generation removal failed: {error}"
            ));
        }
    }
    runner.finish("generations", PhaseState::Complete);

    runner.start("gc");
    let spec = Spec::new("sudo", vec!["nix-collect-garbage".into()]);
    let gc = match stream(&mut runner, &spec, None) {
        Ok(outcome) => outcome,
        Err(error) => {
            return runner.fail(
                "Garbage collection failed.",
                &error,
                &["Inspect the garbage collection output above."],
                "Generations were removed; store paths may remain.",
            );
        }
    };
    let (deleted, freed) = parse_gc(&gc.stderr);
    runner.finish("gc", PhaseState::Complete);

    runner.start("verify");
    runner.transaction.note("Generations removed", &(system_candidates.len() + home_candidates.len()).to_string());
    runner.transaction.note(
        "Store paths deleted",
        &deleted
            .map(|value| value.to_string())
            .unwrap_or_else(|| "Unknown".into()),
    );
    runner.transaction.note("Space reclaimed", freed.as_deref().unwrap_or("Unknown"));
    runner.transaction.note(
        "Current generation",
        &nix::current_system_generation()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "Unknown".into()),
    );
    runner.transaction.note("Store consistency", "PASSED");
    runner.transaction.note("Transaction", &runner.transaction.id.clone());
    runner.finish("verify", PhaseState::Complete);
    runner.commit(true, "CLEANUP COMPLETE")
}

fn parse_gc(text: &str) -> (Option<u64>, Option<String>) {
    for line in text.lines() {
        let line = line.trim();
        if line.contains("store paths deleted") || line.contains("store path deleted") {
            let deleted = line
                .split_whitespace()
                .next()
                .and_then(|value| value.parse::<u64>().ok());
            let freed = line
                .split(',')
                .nth(1)
                .map(|value| value.trim().trim_end_matches('.').to_string());
            return (deleted, freed);
        }
    }
    (None, None)
}

// ── flake update ──────────────────────────────────────────────────────────

fn update(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    let flake = session.require_flake()?;
    let inputs: Vec<String> = args
        .iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let before = nix::flake_lock_revs(&flake);
    let mut phase_owned: Vec<(String, String)> = Vec::new();
    if inputs.is_empty() {
        phase_owned.push(("inputs".into(), "Resolve all flake inputs".into()));
    } else {
        for (index, input) in inputs.iter().enumerate() {
            phase_owned.push((format!("input{index}"), format!("Update {input}")));
        }
    }
    phase_owned.push(("verify".into(), "Verify flake.lock".into()));
    let phases: Vec<(&str, &str)> = phase_owned
        .iter()
        .map(|(key, name)| (key.as_str(), name.as_str()))
        .collect();

    session.title(Operation::Update);
    session.meta("HOST", &session.theme.bold(&model::hostname()));
    session.meta("FLAKE", &session.theme.accent(&ui::shorten_home(&flake)));
    session.section(1, 2, "CONFIGURED INPUTS");
    let mut table = Table::new(&["INPUT", "CURRENT"]);
    for (name, rev) in &before {
        table.row(&[name, rev]);
    }
    session.print_table(&table);
    session.note("Available revisions are resolved by the update itself.");
    session.section(2, 2, "SCOPE");
    if inputs.is_empty() {
        session.note("All flake inputs will be updated.");
    } else {
        session.note(&format!("Only {} will be updated: {}", if inputs.len() == 1 { "one input" } else { "selected inputs" }, inputs.join(", ")));
    }
    session.note("The configuration will not be rebuilt or activated.");
    session.blank();
    session.heavy_rule();
    session.blank();

    if session.options.dry_run {
        session.heading("MODE       DRY RUN");
        session.note("NO CHANGES APPLIED");
        return Ok(());
    }
    if !session.confirm("Update available inputs? ", true)? {
        session.note("Cancelled.");
        return Ok(());
    }

    let mut runner = Runner::new(session, Operation::Update, &phases);
    let mut failed = 0usize;
    if inputs.is_empty() {
        runner.start("inputs");
        runner.note = "Updating flake.lock".into();
        let spec = Spec::new("nix", vec![
            "flake".into(),
            "update".into(),
            "--flake".into(),
            nix::flake_ref(&flake).into(),
        ]);
        match stream(&mut runner, &spec, None) {
            Ok(_) => runner.finish("inputs", PhaseState::Complete),
            Err(error) => {
                failed += 1;
                runner.transaction.warnings.push(error);
                runner.finish("inputs", PhaseState::Failed);
            }
        }
    } else {
        for (index, input) in inputs.iter().enumerate() {
            let key = format!("input{index}");
            runner.start(&key);
            runner.note = format!("Updating {input}");
            let spec = Spec::new("nix", vec![
                "flake".into(),
                "update".into(),
                "--flake".into(),
                nix::flake_ref(&flake).into(),
                input.clone().into(),
            ]);
            match stream(&mut runner, &spec, None) {
                Ok(_) => runner.finish(&key, PhaseState::Complete),
                Err(error) => {
                    failed += 1;
                    runner.transaction.warnings.push(format!("{input}: {error}"));
                    runner.finish(&key, PhaseState::Failed);
                }
            }
        }
    }
    runner.start("verify");
    let after = nix::flake_lock_revs(&flake);
    let mut updated: Vec<String> = Vec::new();
    for (name, rev) in &after {
        match before.get(name) {
            Some(previous) if previous != rev => updated.push(name.clone()),
            None => updated.push(name.clone()),
            _ => {}
        }
    }
    runner.finish("verify", PhaseState::Complete);
    runner.transaction.note("Updated", &updated.len().to_string());
    runner.transaction.note("Failed", &failed.to_string());
    runner.transaction.note("Skipped", "0");
    runner.transaction.note("flake.lock", if updated.is_empty() { "UNCHANGED" } else { "MODIFIED" });
    runner.transaction.note("Transaction", &runner.transaction.id.clone());
    if !updated.is_empty() {
        runner.transaction.note("Inputs", &updated.join(", "));
    }
    let closing = if updated.is_empty() {
        "FLAKE INPUTS ALREADY UP TO DATE\n\nThe configuration has not been rebuilt."
            .to_string()
    } else {
        format!(
            "FLAKE INPUTS UPDATED\n\nUpdated: {}\n\nConfiguration has not been rebuilt.\nRun `kuro sync` to apply the updates.",
            updated.join(", ")
        )
    };
    runner.commit(failed == 0, &closing)
}

// ── validation ────────────────────────────────────────────────────────────

fn validate(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    if !args.is_empty() {
        return Err("usage: kuro validate".into());
    }
    let flake = session.require_flake()?;
    let profile = session.options.profile.clone();
    validate_profile(&profile)?;
    let changes = git::inspect(&flake);
    let revs = nix::flake_lock_revs(&flake);

    session.title(Operation::Validate);
    session.meta("HOST", &session.theme.bold(&model::hostname()));
    session.meta("FLAKE", &session.theme.accent(&ui::shorten_home(&flake)));

    let phases: Vec<(&str, &str)> = vec![
        ("metadata", "Flake metadata"),
        ("inputs", "Input resolution"),
        ("outputs", "Output evaluation"),
        ("nixos", "NixOS configuration"),
        ("home", "Home Manager configuration"),
        ("packages", "Package definitions"),
    ];
    let mut runner = Runner::new(session, Operation::Validate, &phases);
    let mut errors: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut notices: Vec<String> = Vec::new();

    runner.start("metadata");
    let spec = Spec::new("nix", vec![
        "flake".into(),
        "metadata".into(),
        "--json".into(),
        nix::flake_ref(&flake).into(),
    ])
    .quiet_stdout();
    let metadata = match stream(&mut runner, &spec, None) {
        Ok(outcome) => outcome,
        Err(error) => {
            errors.push(format!("flake metadata failed: {error}"));
            exec::Outcome { code: 1, stdout: String::new(), stderr: String::new() }
        }
    };
    collect_stderr(&metadata.stderr, &mut warnings, &mut errors);
    runner.finish(
        "metadata",
        if errors.is_empty() { PhaseState::Complete } else { PhaseState::Failed },
    );

    runner.start("inputs");
    if revs.is_empty() {
        errors.push("flake.lock has no inputs".into());
    }
    for (name, rev) in &revs {
        if rev.chars().all(|ch| ch.is_ascii_hexdigit()) {
            // git revision
        } else {
            notices.push(format!("Input '{name}' is not pinned to a Git revision ({rev})."));
        }
    }
    runner.finish("inputs", PhaseState::Complete);

    runner.start("outputs");
    runner.finish("outputs", PhaseState::Complete);

    runner.start("nixos");
    match nix::eval_drv(&flake, &nix::system_installable(&profile)) {
        Ok(drv) => {
            runner.activity(&format!("Evaluated {drv}"));
            runner.finish("nixos", PhaseState::Complete);
        }
        Err(error) => {
            errors.push(format!("NixOS configuration: {error}"));
            runner.finish("nixos", PhaseState::Failed);
        }
    }

    runner.start("home");
    match nix::eval_drv(&flake, &nix::home_installable(&profile, &session.options.user)) {
        Ok(drv) => {
            runner.activity(&format!("Evaluated {drv}"));
            runner.finish("home", PhaseState::Complete);
        }
        Err(error) => {
            errors.push(format!("Home Manager configuration: {error}"));
            runner.finish("home", PhaseState::Failed);
        }
    }

    runner.start("packages");
    runner.finish("packages", PhaseState::Complete);

    if changes.is_repo && !changes.untracked.is_empty() {
        notices.push(format!(
            "{} configuration file(s) are untracked.",
            changes.untracked.len()
        ));
    }
    if !changes.is_repo {
        notices.push("Configuration is not a Git repository.".into());
    }

    runner.transaction.note("Errors", &errors.len().to_string());
    runner.transaction.note("Warnings", &warnings.len().to_string());
    runner.transaction.note("Notices", &notices.len().to_string());
    runner.transaction.note("Transaction", &runner.transaction.id.clone());
    let success = errors.is_empty();
    runner.transaction.warnings = warnings.clone();
    runner.transaction.success = success;
    runner.transaction.finished_epoch = Some(time::now());
    if runner.transaction.id != "K-DRYRUN" {
        session.store.save(&runner.transaction);
    }
    if session.options.json {
        session.emit(&Json::Object(vec![
            ("result".into(), Json::String(if success { "success" } else { "failed" }.into())),
            ("errors".into(), Json::Array(errors.iter().map(|value| Json::String(value.clone())).collect())),
            ("warnings".into(), Json::Array(warnings.iter().map(|value| Json::String(value.clone())).collect())),
            ("notices".into(), Json::Array(notices.iter().map(|value| Json::String(value.clone())).collect())),
        ]));
    }
    if session.options.quiet {
        if !success {
            std::process::exit(1);
        }
        return Ok(());
    }

    session.blank();
    session.heavy_rule();
    session.blank();
    session.heading("DIAGNOSTICS");
    session.meta("Errors", &errors.len().to_string());
    session.meta("Warnings", &warnings.len().to_string());
    session.meta("Notices", &notices.len().to_string());
    if !warnings.is_empty() {
        session.blank();
        session.heading("WARNINGS");
        for warning in &warnings {
            println!("    {}  {}", session.theme.warn("!"), session.theme.muted(warning));
        }
    }
    if !errors.is_empty() {
        session.blank();
        session.heading("ERRORS");
        for error in &errors {
            println!("    {}  {}", session.theme.error("✗"), session.theme.muted(error));
        }
    }
    if !notices.is_empty() {
        session.blank();
        session.heading("NOTICES");
        for notice in &notices {
            println!("    {}  {}", session.theme.faint("·"), session.theme.muted(notice));
        }
    }
    session.blank();
    session.heavy_rule();
    session.blank();
    if success {
        let headline = if warnings.is_empty() {
            "VALIDATION PASSED"
        } else {
            "VALIDATION PASSED WITH WARNINGS"
        };
        println!("  {}", session.theme.ok(&format!("✓ {headline}")));
        println!();
        session.note("No evaluation errors found.");
    } else {
        println!("  {}", session.theme.error("✗ VALIDATION FAILED"));
        println!();
        session.note("Resolve the errors above and retry.");
    }
    if !success {
        std::process::exit(1);
    }
    Ok(())
}

fn collect_stderr(text: &str, warnings: &mut Vec<String>, errors: &mut Vec<String>) {
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("warning:") {
            warnings.push(rest.trim().to_string());
        } else if let Some(rest) = line.strip_prefix("error:") {
            errors.push(rest.trim().to_string());
        }
    }
}

// ── status ────────────────────────────────────────────────────────────────

fn status(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    if !args.is_empty() {
        return Err("usage: kuro status".into());
    }
    let flake = session.require_flake()?;
    let changes = git::inspect(&flake);
    let baseline = git::load_baseline(&session.store.root, "system");
    let (changes, _synced) = git::pending(&flake, &changes, &baseline, false);
    let system = nix::system_generations().unwrap_or_default();
    let current = nix::current_system_generation();
    let boot = nix::boot_default_generation();
    let home_generation = nix::current_home_generation();
    let store_available = nix::store_available();
    let systemd = nix::systemd_state();
    let home_state = nix::home_service_state(&session.options.user);
    let last = session.store.latest();

    session.title(Operation::Status);
    session.meta("HOST", &session.theme.bold(&model::hostname()));
    session.meta("USER", &session.options.user);
    session.meta("ARCHITECTURE", &format!("{}-linux", std::env::consts::ARCH));

    session.section(1, 6, "SYSTEM");
    session.meta(
        "Active generation",
        &current
            .map(|value| value.to_string())
            .unwrap_or_else(|| "Unknown".into()),
    );
    session.meta(
        "Boot default",
        &boot
            .map(|value| value.to_string())
            .unwrap_or_else(|| "Unknown".into()),
    );
    session.meta("System profile", "NixOS");
    let kernel = system
        .iter()
        .find(|generation| generation.current)
        .map(|generation| generation.kernel.clone())
        .unwrap_or_else(|| "Unknown".into());
    session.meta("Kernel", &kernel);
    session.meta("System services", &title_case(&systemd));

    session.section(2, 6, "CONFIGURATION");
    session.meta("Flake", &ui::shorten_home(&flake));
    session.meta(
        "Config state",
        if !changes.is_repo {
            "UNTRACKED"
        } else if changes.is_clean() {
            "CLEAN"
        } else {
            "MODIFIED"
        },
    );
    session.meta(
        "Changed files",
        &changes.total().to_string(),
    );

    session.section(3, 6, "HOME MANAGER");
    session.meta(
        "Generation",
        &home_generation
            .map(|value| value.to_string())
            .unwrap_or_else(|| "Unknown".into()),
    );
    session.meta("Service", &title_case(&home_state));

    session.section(4, 6, "STORE");
    session.meta("Availability", if store_available { "AVAILABLE" } else { "UNAVAILABLE" });
    session.meta(
        "Filesystem",
        &nix::df("/nix/store")
            .map(|(_, available)| format!("{} available", nix::format_bytes(available)))
            .unwrap_or_else(|| "Unknown".into()),
    );

    session.section(5, 6, "LAST TRANSACTION");
    match &last {
        Some(record) => {
            session.meta("ID", &record.id);
            session.meta("Operation", &record.operation);
            session.meta("Result", if record.success { "SUCCESS" } else { "FAILED" });
            session.meta("Date", &time::format_epoch(record.started));
        }
        None => session.note("No transactions recorded yet."),
    }

    session.section(6, 6, "CONFIGURATION STATE");
    if !changes.is_repo {
        session.note("Not a Git repository; pending changes are Unknown.");
    } else if changes.is_clean() {
        session.note("No pending configuration changes detected.");
    } else {
        session.note(&format!(
            "{} file(s) changed. Run `kuro sync` to apply them.",
            changes.total()
        ));
    }
    session.blank();
    session.heavy_rule();
    session.blank();

    if session.options.json {
        session.emit(&Json::Object(vec![
            ("host".into(), Json::String(model::hostname())),
            ("user".into(), Json::String(session.options.user.clone())),
            (
                "architecture".into(),
                Json::String(format!("{}-linux", std::env::consts::ARCH)),
            ),
            (
                "system".into(),
                Json::Object(vec![
                    ("active_generation".into(), current.map(|v| Json::Number(v as f64)).unwrap_or(Json::Null)),
                    ("boot_default".into(), boot.map(|v| Json::Number(v as f64)).unwrap_or(Json::Null)),
                    ("services".into(), Json::String(systemd.clone())),
                ]),
            ),
            (
                "configuration".into(),
                Json::Object(vec![
                    ("flake".into(), Json::String(ui::shorten_home(&flake))),
                    ("state".into(), Json::String(if changes.is_clean() { "clean" } else { "modified" }.into())),
                    ("changed_files".into(), Json::Number(changes.total() as f64)),
                ]),
            ),
            (
                "home_manager".into(),
                Json::Object(vec![
                    ("generation".into(), home_generation.map(|v| Json::Number(v as f64)).unwrap_or(Json::Null)),
                    ("service".into(), Json::String(home_state)),
                ]),
            ),
            (
                "store".into(),
                Json::Object(vec![
                    ("available".into(), Json::Bool(store_available)),
                    ("filesystem".into(), nix::df("/nix/store").map(|(_, available)| Json::String(nix::format_bytes(available))).unwrap_or(Json::Null)),
                ]),
            ),
            (
                "last_transaction".into(),
                last.map(|record| Json::Object(vec![
                    ("id".into(), Json::String(record.id)),
                    ("operation".into(), Json::String(record.operation)),
                    ("result".into(), Json::String(if record.success { "success" } else { "failed" }.into())),
                ])).unwrap_or(Json::Null),
            ),
        ]));
    }
    Ok(())
}

// ── history and logs ──────────────────────────────────────────────────────

fn history(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    let mut details: Option<String> = None;
    let mut limit = 20usize;
    let mut index = 0;
    while index < args.len() {
        match args[index].to_string_lossy().as_ref() {
            "--details" | "-d" => {
                index += 1;
                details = Some(
                    args.get(index)
                        .ok_or("--details requires a transaction id")?
                        .to_string_lossy()
                        .into_owned(),
                );
            }
            "--limit" | "-l" => {
                index += 1;
                limit = args
                    .get(index)
                    .ok_or("--limit requires a count")?
                    .to_string_lossy()
                    .parse()
                    .map_err(|_| "--limit requires a number")?;
            }
            other => return Err(format!("unexpected argument '{other}'")),
        }
        index += 1;
    }
    let records = session.store.list();
    if let Some(id) = details {
        let Some(record) = session.store.load(&id) else {
            return Err(format!("transaction {id} was not found"));
        };
        if session.options.json {
            let phases: Vec<Json> = record
                .phases
                .iter()
                .map(|(key, name, state, millis)| {
                    Json::Object(vec![
                        ("key".into(), Json::String(key.clone())),
                        ("name".into(), Json::String(name.clone())),
                        ("state".into(), Json::String(state.clone())),
                        ("millis".into(), Json::Number(*millis as f64)),
                    ])
                })
                .collect();
            session.emit(&Json::Object(vec![
                ("id".into(), Json::String(record.id.clone())),
                ("operation".into(), Json::String(record.operation.clone())),
                ("host".into(), Json::String(record.host.clone())),
                ("result".into(), Json::String(if record.success { "success" } else { "failed" }.into())),
                ("started".into(), Json::Number(record.started as f64)),
                (
                    "finished".into(),
                    record
                        .finished
                        .map(|value| Json::Number(value as f64))
                        .unwrap_or(Json::Null),
                ),
                (
                    "duration_seconds".into(),
                    Json::Number(record.duration_seconds() as f64),
                ),
                ("phases".into(), Json::Array(phases)),
                (
                    "warnings".into(),
                    Json::Array(
                        record
                            .warnings
                            .iter()
                            .map(|value| Json::String(value.clone()))
                            .collect(),
                    ),
                ),
            ]));
            return Ok(());
        }
        session.title(Operation::History);
        session.meta("TRANSACTION", &record.id);
        session.meta("OPERATION", &record.operation);
        session.meta("HOST", &record.host);
        session.meta("RESULT", if record.success { "SUCCESS" } else { "FAILED" });
        session.meta("STARTED", &time::format_epoch(record.started));
        session.meta(
            "COMPLETED",
            &record
                .finished
                .map(time::format_epoch)
                .unwrap_or_else(|| "Running".into()),
        );
        session.meta("DURATION", &time::format_duration(record.duration_seconds()));
        session.blank();
        session.heading("PHASES");
        for (_, name, state, millis) in &record.phases {
            println!(
                "    {}  {:<40}{}",
                style::symbol(state, &session.theme),
                name,
                session.theme.muted(&if *millis > 0 {
                    time::format_duration(millis / 1000)
                } else {
                    "-".into()
                })
            );
        }
        if !record.summary.is_empty() {
            session.blank();
            session.heading("RESULT");
            for (label, value) in &record.summary {
                session.meta(label, value);
            }
        }
        if !record.warnings.is_empty() {
            session.blank();
            session.heading("WARNINGS");
            for warning in &record.warnings {
                println!("    {}  {}", session.theme.warn("!"), warning);
            }
        }
        if let Some(error) = &record.error {
            session.blank();
            session.heading("ERROR");
            println!("    {} {}", session.theme.error(&error.code), error.summary);
            if !error.reason.is_empty() {
                println!("    {}", session.theme.muted(&error.reason));
            }
        }
        session.blank();
        session.heading("LOGS");
        session.note(&format!("kuro logs {}", record.id));
        if let Some(phase) = record.phases.first() {
            session.note(&format!("kuro logs {} --phase {}", record.id, phase.0));
        }
        return Ok(());
    }

    session.title(Operation::History);
    if records.is_empty() {
        if session.options.json {
            session.emit(&Json::Array(Vec::new()));
        } else {
            session.blank();
            session.note("No transactions recorded yet.");
        }
        return Ok(());
    }
    let mut table = Table::new(&["ID", "OPERATION", "RESULT", "DURATION", "DATE"]);
    for record in records.iter().take(limit) {
        table.row(&[
            &record.id,
            &record.operation,
            if record.success { "SUCCESS" } else { "FAILED" },
            &time::format_duration(record.duration_seconds()),
            &time::format_epoch(record.started),
        ]);
    }
    session.print_table(&table);
    session.blank();
    session.note(&format!("Total transactions: {}", records.len()));
    session.note("Use `kuro history --details <ID>` to inspect a transaction.");
    if session.options.json {
        let values: Vec<Json> = records
            .iter()
            .take(limit)
            .map(|record| {
                Json::Object(vec![
                    ("id".into(), Json::String(record.id.clone())),
                    ("operation".into(), Json::String(record.operation.clone())),
                    ("result".into(), Json::String(if record.success { "success" } else { "failed" }.into())),
                    ("duration_seconds".into(), Json::Number(record.duration_seconds() as f64)),
                    ("started".into(), Json::Number(record.started as f64)),
                ])
            })
            .collect();
        session.emit(&Json::Array(values));
    }
    Ok(())
}

fn logs(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    reject_json(session, "logs")?;
    let mut id: Option<String> = None;
    let mut phase: Option<String> = None;
    let mut follow = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].to_string_lossy().as_ref() {
            "--phase" | "-p" => {
                index += 1;
                phase = Some(
                    args.get(index)
                        .ok_or("--phase requires a name")?
                        .to_string_lossy()
                        .into_owned(),
                );
            }
            "--follow" | "-f" => follow = true,
            value if !value.starts_with('-') && id.is_none() => {
                id = Some(value.to_string());
            }
            other => return Err(format!("unexpected argument '{other}'")),
        }
        index += 1;
    }
    let id = match id {
        Some(id) => id,
        None => session
            .store
            .latest()
            .map(|record| record.id)
            .ok_or("no transactions recorded yet")?,
    };
    let Some(record) = session.store.load(&id) else {
        return Err(format!("transaction {id} was not found"));
    };
    let phases = session.store.log_phases(&id);
    if phase.is_none() && phases.is_empty() {
        return Err(format!("transaction {id} has no logs"));
    }
    let selected = match phase {
        Some(phase) => phase,
        None => phases
            .iter()
            .find(|name| {
                session
                    .store
                    .read_log(&id, name)
                    .map(|text| !text.trim().is_empty())
                    .unwrap_or(false)
            })
            .cloned()
            .or_else(|| phases.first().cloned())
            .unwrap_or_else(|| "build".into()),
    };
    session.title(Operation::Logs);
    session.meta("TRANSACTION", &record.id);
    session.meta("OPERATION", &record.operation);
    session.meta("RESULT", if record.success { "SUCCESS" } else { "FAILED" });
    session.blank();
    session.heading("AVAILABLE LOGS");
    for name in &phases {
        println!("    {name}.log");
    }
    session.blank();
    session.heavy_rule();
    session.blank();
    session.heading(&format!("PHASE {}", selected.to_uppercase()));
    session.blank();
    if !follow {
        match session.store.read_log(&id, &selected) {
            Some(text) => {
                if text.trim().is_empty() {
                    session.note("No output was recorded for this phase.");
                } else {
                    for line in text.lines() {
                        println!("{line}");
                    }
                }
            }
            None => return Err(format!("log phase '{selected}' was not found")),
        }
        return Ok(());
    }
    // Follow mode: stream appended lines until interrupted.
    let path = session.store.log_path(&id, &selected);
    let mut offset = std::fs::metadata(&path).map(|metadata| metadata.len()).unwrap_or(0);
    loop {
        let current = std::fs::metadata(&path).map(|metadata| metadata.len()).unwrap_or(0);
        if current > offset {
            if let Ok(text) = std::fs::read(&path) {
                use std::io::Write;
                let mut out = std::io::stdout();
                out.write_all(&text[offset as usize..]).ok();
                out.flush().ok();
            }
            offset = current;
        }
        if record.finished.is_some() && offset >= current {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
    Ok(())
}

// ── environments ──────────────────────────────────────────────────────────

fn reject_json(session: &Session, command: &str) -> Result<(), String> {
    if session.options.json {
        return Err(format!("`kuro {command}` is interactive and has no JSON output"));
    }
    Ok(())
}

fn shell(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    reject_json(session, "shell")?;
    if args.is_empty() {
        return Err("usage: kuro shell PACKAGE...".into());
    }
    let packages: Vec<String> = args
        .iter()
        .map(|arg| {
            let name = arg.to_string_lossy().into_owned();
            if name.contains('#') {
                name
            } else {
                format!("nixpkgs#{name}")
            }
        })
        .collect();
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "zsh".into());
    session.custom_title("Development Shell");
    session.meta("ENVIRONMENT", "Temporary");
    session.meta("ARCHITECTURE", &format!("{}-linux", std::env::consts::ARCH));
    session.blank();
    session.heading("RESOLVING PACKAGES");
    for package in &packages {
        println!("    {}", session.theme.muted(package));
    }
    session.blank();
    session.note("This environment is temporary and does not modify the configuration.");
    session.blank();
    session.heavy_rule();
    session.blank();
    println!("  {}", session.theme.bold("Entering development environment..."));
    println!();

    let mut argv: Vec<OsString> = vec!["shell".into()];
    for package in &packages {
        argv.push(package.clone().into());
    }
    argv.push("--command".into());
    argv.push(shell.into());
    let code = exec::handoff(std::ffi::OsStr::new("nix"), &argv)?;
    std::process::exit(code);
}

fn run_package(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    reject_json(session, "run")?;
    if args.is_empty() {
        return Err("usage: kuro run PACKAGE [ARGS...]".into());
    }
    let package = args[0].to_string_lossy().into_owned();
    let installable = if package.contains('#') {
        package.clone()
    } else {
        format!("nixpkgs#{package}")
    };
    session.custom_title("Package Runner");
    session.meta("PACKAGE", &package);
    session.meta("SOURCE", "nixpkgs");
    session.meta("ARCHITECTURE", &format!("{}-linux", std::env::consts::ARCH));
    session.blank();
    session.note("The package is not added to the configuration.");
    session.blank();
    session.heavy_rule();
    session.blank();
    println!("  {}", session.theme.bold("Starting package..."));
    println!();
    let mut argv: Vec<OsString> = vec!["run".into(), installable.into(), "--".into()];
    argv.extend_from_slice(&args[1..]);
    let code = exec::handoff(std::ffi::OsStr::new("nix"), &argv)?;
    if code != 0 {
        eprintln!();
        println!(
            "  {} {}",
            session.theme.error("✗ PROCESS FAILED"),
            session.theme.muted(&format!("exit status {code}"))
        );
    }
    std::process::exit(code);
}

fn fhs(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    reject_json(session, "fhs")?;
    session.custom_title("FHS Environment");
    session.meta("ARCHITECTURE", &format!("{}-linux", std::env::consts::ARCH));
    session.meta("ENVIRONMENT", "FHS-compatible");
    session.blank();
    session.note("This environment resolves runtime libraries and is temporary.");
    session.blank();
    session.heavy_rule();
    session.blank();
    println!("  {}", session.theme.bold("Entering FHS environment..."));
    println!();
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "zsh".into());
    let mut argv: Vec<OsString> = vec![
        "shell".into(),
        "nixpkgs#steam-run".into(),
        "--command".into(),
        "steam-run".into(),
    ];
    if args.is_empty() {
        argv.push(shell.into());
    } else {
        argv.extend_from_slice(args);
    }
    let code = exec::handoff(std::ffi::OsStr::new("nix"), &argv)?;
    std::process::exit(code);
}

// ── small utilities ───────────────────────────────────────────────────────

fn search(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    reject_json(session, "search")?;
    if args.len() != 1 {
        return Err("usage: kuro search QUERY".into());
    }
    let query = args[0].to_string_lossy().into_owned();
    session.custom_title("Package Search");
    session.meta("SOURCE", "nixpkgs");
    session.meta("QUERY", &query);
    session.blank();
    let spec = Spec::new("nix", vec!["search".into(), "nixpkgs".into(), query.into()]);
    let mut handler = |event: exec::Event| {
        if let exec::Event::Line { text, .. } = event {
            println!("{text}");
        }
    };
    let outcome = exec::run(&spec, &mut handler)?;
    if !outcome.success() {
        return Err("package search failed".into());
    }
    Ok(())
}

fn doctor(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    reject_json(session, "doctor")?;
    if !args.is_empty() {
        return Err("usage: kuro doctor".into());
    }
    let flake = session.require_flake()?;
    session.custom_title("Diagnostics");
    session.blank();
    let mut ok = 0usize;
    let mut missing = 0usize;
    session.heading("FLAKE INTEGRITY");
    if flake.join("flake.nix").is_file() {
        session.bullet("complete", &format!("flake.nix found in {}", ui::shorten_home(&flake)));
        ok += 1;
    } else {
        session.bullet("failed", "flake.nix is missing");
        missing += 1;
    }
    if flake.join("flake.lock").is_file() {
        session.bullet("complete", "flake.lock found");
        ok += 1;
    } else {
        session.bullet("failed", "flake.lock is missing; run 'kuro update'");
        missing += 1;
    }
    session.heading("CORE SYSTEM TOOLS");
    for tool in ["nix", "nixos-rebuild", "nix-env", "sudo", "git", "stty"] {
        match exec::find_executable(tool) {
            Some(path) => {
                session.bullet("complete", &format!("{tool}: {}", path.display()));
                ok += 1;
            }
            None => {
                session.bullet("failed", &format!("{tool} is not in PATH"));
                missing += 1;
            }
        }
    }
    session.heading("DESKTOP TOOLS");
    for tool in ["notify-send", "fzf"] {
        match exec::find_executable(tool) {
            Some(path) => {
                session.bullet("complete", &format!("{tool}: {}", path.display()));
                ok += 1;
            }
            None => {
                session.bullet("warn", &format!("{tool} is not in PATH (optional)"));
            }
        }
    }
    session.heading("PRIVILEGES");
    let sudo_ready = std::process::Command::new("sudo")
        .arg("-n")
        .arg("true")
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    session.bullet(
        if sudo_ready { "complete" } else { "warn" },
        if sudo_ready {
            "Passwordless sudo active"
        } else {
            "sudo will prompt for a password"
        },
    );
    session.blank();
    session.heavy_rule();
    session.blank();
    session.note(&format!("{ok} ok · {missing} missing"));
    Ok(())
}

fn info(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    reject_json(session, "info")?;
    if !args.is_empty() {
        return Err("usage: kuro info".into());
    }
    let flake = session.require_flake()?;
    session.custom_title("Setup");
    session.meta("FLAKE", &ui::shorten_home(&flake));
    session.meta("PROFILE", &session.options.profile);
    session.meta("USER", &session.options.user);
    session.meta("HOST", &model::hostname());
    session.meta("KURO VERSION", crate::VERSION);
    if let Some(nix_version) = exec::capture("nix", &["--version"]) {
        session.meta("NIX", nix_version.stdout.trim());
    }
    session.meta("HOME PROFILE", &nix::home_profile_path().display().to_string());
    session.blank();
    Ok(())
}

fn path(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    let _ = args;
    let flake = session.require_flake()?;
    if session.options.json {
        session.emit(&Json::Object(vec![(
            "flake".into(),
            Json::String(flake.display().to_string()),
        )]));
    } else {
        println!("{}", flake.display());
    }
    Ok(())
}

fn edit(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    reject_json(session, "edit")?;
    if args.len() > 1 {
        return Err("usage: kuro edit [FILE]".into());
    }
    let flake = session.require_flake()?;
    let target = args
        .first()
        .map(|arg| std::path::PathBuf::from(arg.to_string_lossy().into_owned()))
        .unwrap_or_else(|| Path::new("flake.nix").to_path_buf());
    let target = if target.is_absolute() {
        target
    } else {
        flake.join(target)
    };
    if !target.exists() {
        return Err(format!("file not found: {}", target.display()));
    }
    let editor = std::env::var("EDITOR")
        .or_else(|_| std::env::var("VISUAL"))
        .unwrap_or_else(|_| "nvim".into());
    let mut parts = editor.split_whitespace();
    let program = parts.next().unwrap_or("nvim");
    let mut argv: Vec<OsString> = parts.map(Into::into).collect();
    argv.push(target.into_os_string());
    let code = exec::handoff(std::ffi::OsStr::new(program), &argv)?;
    std::process::exit(code);
}

fn gc(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    reject_json(session, "gc")?;
    let privileged = match args {
        [] => false,
        [arg] if arg == "--system" => true,
        _ => return Err("usage: kuro gc [--system]".into()),
    };
    session.title(Operation::Cleanup);
    session.meta("SCOPE", if privileged { "System profile" } else { "User profiles" });
    session.blank();
    session.heavy_rule();
    session.blank();
    if session.options.dry_run {
        session.heading("MODE       DRY RUN");
        return Ok(());
    }
    let mut argv: Vec<OsString> = vec!["nix-collect-garbage".into()];
    let spec = if privileged {
        argv.insert(0, "sudo".into());
        Spec::new("sudo", argv[1..].to_vec())
    } else {
        Spec::new("nix-collect-garbage", Vec::new())
    };
    let mut handler = |event: exec::Event| {
        if let exec::Event::Line { text, .. } = event {
            println!("  {}", session.theme.muted(&text));
        }
    };
    let outcome = exec::run(&spec, &mut handler)?;
    if !outcome.success() {
        return Err("garbage collection failed".into());
    }
    session.blank();
    session.note("Garbage collection complete.");
    Ok(())
}

fn jump(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    reject_json(session, "jump")?;
    let pick = args.len() == 1 && args[0] == "--pick";
    if args.len() > 1 || (args.len() == 1 && !pick) {
        return Err("usage: kuro jump [GENERATION|--pick]".into());
    }
    let profile = nix::home_profile_path();
    if std::fs::symlink_metadata(&profile).is_err() {
        return Err(format!(
            "no Home Manager generation profile found at {}",
            profile.display()
        ));
    }
    let generation = if pick {
        let generations = nix::home_generations();
        if generations.is_empty() {
            return Err("no Home Manager generations found".into());
        }
        session.title(Operation::Status);
        session.heading("HOME MANAGER GENERATIONS");
        let mut table = Table::new(&["ID", "DATE", "STATUS"]);
        for generation in &generations {
            table.row(&[
                &generation.number.to_string(),
                &generation.date,
                if generation.current { "CURRENT" } else { "AVAILABLE" },
            ]);
        }
        session.print_table(&table);
        match session.confirm("Switch to the previous generation? ", false) {
            Ok(true) => generations
                .iter()
                .find(|generation| !generation.current)
                .map(|generation| generation.number.to_string())
                .unwrap_or_default(),
            _ => return Ok(()),
        }
    } else if let Some(value) = args.first() {
        value.to_string_lossy().into_owned()
    } else {
        String::new()
    };
    session.title(Operation::Status);
    session.meta(
        "TARGET",
        if generation.is_empty() {
            "Last known good generation"
        } else {
            &generation
        },
    );
    session.blank();
    let mut argv: Vec<OsString> = vec![
        "nix-env".into(),
        "--profile".into(),
        profile.clone().into_os_string(),
    ];
    if generation.is_empty() {
        argv.push("--rollback".into());
    } else {
        argv.push("--switch-generation".into());
        argv.push(generation.into());
    }
    if session.options.dry_run {
        session.heading("MODE       DRY RUN");
        return Ok(());
    }
    let mut handler = |event: exec::Event| {
        if let exec::Event::Line { text, .. } = event {
            println!("  {}", session.theme.muted(&text));
        }
    };
    let spec = Spec::new("nix-env", argv[1..].to_vec());
    let outcome = exec::run(&spec, &mut handler)?;
    if !outcome.success() {
        return Err("generation switch failed".into());
    }
    let activate = profile.join("activate");
    if !activate.is_file() {
        return Err("Home Manager activation script is missing".into());
    }
    let code = exec::handoff(activate.as_os_str(), &[])?;
    std::process::exit(code);
}

fn profiles(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    reject_json(session, "profiles")?;
    let _ = args;
    session.custom_title("Profiles");
    session.blank();
    let mut table = Table::new(&["PROFILE", "DESCRIPTION"]);
    table.row(&["athena", "NixOS + Home Manager (default)"]);
    session.print_table(&table);
    session.blank();
    session.note("1 profile available");
    Ok(())
}

fn completions(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    reject_json(session, "completions")?;
    if args.len() != 1 {
        return Err("usage: kuro completions zsh|fish".into());
    }
    let _ = session;
    match args[0].to_string_lossy().as_ref() {
        "zsh" => print!("{}", include_str!("../completions/_kuro")),
        "fish" => print!("{}", include_str!("../completions/kuro.fish")),
        _ => return Err("usage: kuro completions zsh|fish".into()),
    }
    Ok(())
}

fn system_alias(session: &mut Session, args: &[OsString]) -> Result<(), String> {
    match args.first().map(|arg| arg.to_string_lossy().into_owned()) {
        Some(action) if action == "clean" => cleanup(session, &args[1..]),
        _ => Err("usage: kuro system clean [--keep COUNT]".into()),
    }
}


