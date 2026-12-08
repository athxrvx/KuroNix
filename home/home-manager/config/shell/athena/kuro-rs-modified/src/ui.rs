// Session and screen rendering: banners, section headings, live phase blocks,
// prompts, completion reports, error diagnostics and JSON output.

use crate::exec;
use crate::history::Store;
use crate::json::Json;
use crate::model::{Operation, PhaseState, Transaction};
use crate::nix;
use crate::style::{self, Theme};
use std::collections::VecDeque;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Clone, Default)]
pub struct Options {
    pub dry_run: bool,
    pub verbose: bool,
    pub quiet: bool,
    pub no_banner: bool,
    pub no_color: bool,
    pub yes: bool,
    pub json: bool,
    pub keep_going: bool,
    pub flake: Option<PathBuf>,
    pub profile: String,
    pub user: String,
}

pub struct Session {
    pub options: Options,
    pub theme: Theme,
    pub store: Store,
    pub flake: Option<PathBuf>,
}

impl Session {
    pub fn new(options: Options) -> Self {
        let theme = Theme::detect(options.no_color);
        Self {
            options,
            theme,
            store: Store::discover(),
            flake: None,
        }
    }

    pub fn require_flake(&mut self) -> Result<PathBuf, String> {
        if let Some(flake) = &self.flake {
            return Ok(flake.clone());
        }
        let flake = match &self.options.flake {
            Some(path) => {
                let path = if path.is_absolute() {
                    path.clone()
                } else {
                    std::env::current_dir().unwrap_or_default().join(path)
                };
                if !path.join("flake.nix").is_file() {
                    return Err(format!("no flake.nix in '{}'", path.display()));
                }
                path
            }
            None => {
                let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
                nix::find_flake(&cwd).ok_or_else(|| {
                    "could not find flake.nix; run inside the configuration or pass --flake PATH"
                        .to_string()
                })?
            }
        };
        self.flake = Some(flake.clone());
        Ok(flake)
    }

    pub fn flake_dir(&self) -> PathBuf {
        self.flake.clone().unwrap_or_default()
    }

    pub fn flake_label(&self) -> String {
        self.flake
            .as_ref()
            .map(|path| shorten_home(path))
            .unwrap_or_else(|| "Unknown".into())
    }

    pub fn is_interactive(&self) -> bool {
        io::stdout().is_terminal()
    }

    pub fn print(&self, text: &str) {
        if !self.options.quiet {
            println!("{text}");
        }
    }

    pub fn banner(&self) {
        if self.options.no_banner || self.options.quiet {
            return;
        }
        println!();
        println!(
            "  {}  {}   {}",
            self.theme.primary_bold("KURO"),
            self.theme.muted("System Manager"),
            self.theme.faint(&format!("v{}", crate::VERSION))
        );
        println!(
            "  {}  ·  {}  ·  {}",
            self.theme.bold(&crate::model::hostname()),
            self.theme.muted(&self.options.user),
            self.theme.accent(&self.flake_label())
        );
        println!("  {}", style::rule(&self.theme, false));
        println!();
    }

    pub fn title(&self, operation: Operation) {
        if self.options.quiet {
            return;
        }
        println!();
        println!(
            "  {}",
            self.theme
                .primary_bold(&format!("{} · {}", "KURO", operation.title()))
        );
        println!("  {}", style::rule(&self.theme, false));
    }

    pub fn custom_title(&self, text: &str) {
        if self.options.quiet {
            return;
        }
        println!();
        println!("  {}", self.theme.primary_bold(&format!("KURO · {text}")));
        println!("  {}", style::rule(&self.theme, false));
    }

    pub fn section(&self, index: usize, total: usize, title: &str) {
        if self.options.quiet {
            return;
        }
        println!();
        println!("  {}", self.theme.heading(&format!("[{index}/{total}] {title}")));
        println!("  {}", self.theme.faint(&"─".repeat(style::rule_width())));
    }

    pub fn heading(&self, title: &str) {
        if self.options.quiet {
            return;
        }
        println!("  {}", self.theme.heading(title));
    }

    pub fn meta(&self, label: &str, value: &str) {
        if self.options.quiet {
            return;
        }
        println!("{}", style::meta_line(&self.theme, label, value));
    }

    pub fn meta_pair(&self, left: (&str, &str), right: (&str, &str)) {
        if self.options.quiet {
            return;
        }
        println!("{}", style::meta_pair(&self.theme, left, right));
    }

    pub fn bullet(&self, state: &str, text: &str) {
        if self.options.quiet {
            return;
        }
        println!("    {}  {}", style::symbol(state, &self.theme), text);
    }

    pub fn note(&self, text: &str) {
        if self.options.quiet {
            return;
        }
        println!("  {}", self.theme.muted(text));
    }

    pub fn blank(&self) {
        if !self.options.quiet {
            println!();
        }
    }

    pub fn heavy_rule(&self) {
        if self.options.quiet {
            return;
        }
        println!("  {}", style::rule(&self.theme, true));
    }

    pub fn table(&self, table: &style::Table) -> Vec<String> {
        table.render(&self.theme)
    }

    pub fn print_table(&self, table: &style::Table) {
        if self.options.quiet {
            return;
        }
        for line in table.render(&self.theme) {
            println!("{line}");
        }
    }

    pub fn confirm(&self, question: &str, default_yes: bool) -> Result<bool, String> {
        if self.options.yes {
            return Ok(true);
        }
        if self.options.dry_run {
            return Ok(false);
        }
        if self.options.json {
            return Err("confirmation required with --json; pass --yes to proceed".into());
        }
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return Err(
                "confirmation required in non-interactive mode; pass --yes to proceed".into(),
            );
        }
        let hint = if default_yes { "[Y/n]" } else { "[y/N]" };
        print!("  {} {} ", self.theme.bold(question), self.theme.faint(hint));
        io::stdout().flush().ok();
        let mut line = String::new();
        io::stdin()
            .lock()
            .read_line(&mut line)
            .map_err(|error| format!("could not read confirmation: {error}"))?;
        let answer = line.trim().to_lowercase();
        if answer.is_empty() {
            return Ok(default_yes);
        }
        Ok(answer == "y" || answer == "yes")
    }

    pub fn complete(&self, transaction: &Transaction, headline: &str, closing: &str) {
        if self.options.quiet {
            return;
        }
        println!();
        println!("  {}", style::rule(&self.theme, true));
        println!("  {}", self.theme.ok(&format!("✓ {headline}")));
        println!();

        for (label, value) in &transaction.summary {
            println!(
                "  {:<28}{}",
                self.theme.meta_label(label),
                self.theme.text(value)
            );
        }
        if !transaction.warnings.is_empty() {
            println!();
            self.heading("WARNINGS");
            for warning in &transaction.warnings {
                println!("    {}  {}", self.theme.warn("!"), self.theme.warn(warning));
            }
        }
        println!();
        println!(
            "  {:<28}{}",
            self.theme.meta_label("Duration"),
            self.theme.text(&crate::time::format_duration(
                transaction.duration().as_secs()
            ))
        );
        println!();
        println!("  {}", style::rule(&self.theme, true));
        println!();
        for line in closing.lines() {
            println!("  {}", self.theme.bold(line));
        }
        println!();
    }

    pub fn failed(&self, transaction: &Transaction, closing: &str) {
        if self.options.quiet || self.options.json {
            return;
        }
        if let Some(diagnostic) = &transaction.error {
            println!();
            println!("  {}", style::rule(&self.theme, true));
            println!(
                "  {} {}",
                self.theme.error("ERROR"),
                self.theme.bold(&diagnostic.code)
            );
            println!();
            println!("    {}", self.theme.bold(&diagnostic.summary));
            if !diagnostic.reason.is_empty() {
                println!();
                self.heading("REASON");
                for line in diagnostic.reason.lines() {
                    println!("    {}", self.theme.muted(line));
                }
            }
            if !diagnostic.state.is_empty() {
                println!();
                self.heading("SYSTEM STATE");
                for (label, value) in &diagnostic.state {
                    println!(
                        "    {:<26}{}",
                        self.theme.meta_label(label),
                        self.theme.text(value)
                    );
                }
            }
            if !diagnostic.recovery.is_empty() {
                println!();
                self.heading("RECOVERY");
                for (index, step) in diagnostic.recovery.iter().enumerate() {
                    println!("    {}. {}", index + 1, self.theme.text(step));
                }
            }
            println!();
            self.heading("DIAGNOSTICS");
            println!(
                "    {}",
                self.theme.muted(&format!(
                    "Run `kuro logs {} --follow` for the full transaction log.",
                    transaction.id
                ))
            );
            println!();
            println!("  {}", style::rule(&self.theme, true));
            println!();
        }
        if !self.options.quiet {
            println!("  {}", self.theme.error("✗ TRANSACTION FAILED"));
            println!();
            for line in closing.lines() {
                println!("  {}", self.theme.bold(line));
            }
            println!();
        }
    }

    pub fn emit(&self, value: &Json) {
        println!("{}", value.render(Some(2)));
    }

    pub fn warn(&self, text: &str) {
        eprintln!("  {}  {}", self.theme.warn("!"), text);
    }

    pub fn fail(&self, message: &str) -> ! {
        eprintln!("  {}  {}", self.theme.error("✗"), message);
        std::process::exit(2)
    }
}

fn visible(text: &str) -> usize {
    style::visible_width(text)
}

pub fn shorten_home(path: &std::path::Path) -> String {
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        if let Ok(relative) = path.strip_prefix(&home) {
            return format!("~/{}", relative.display());
        }
    }
    path.display().to_string()
}

/// A fixed-height live block that redraws in place on a real terminal and
/// degrades to append-only output when piped.
pub struct Live {
    enabled: bool,
    interactive: bool,
    last_lines: usize,
    last_draw: Instant,
    activity: VecDeque<String>,
    window: usize,
    printed_states: Vec<PhaseState>,
    printed_activity: Option<String>,
    silent: bool,
    frame: usize,
}

impl Live {
    pub fn new(session: &Session) -> Self {
        let interactive = session.is_interactive() && !session.options.quiet;
        Self {
            enabled: interactive,
            interactive,
            last_lines: 0,
            last_draw: Instant::now() - Duration::from_secs(1),
            activity: VecDeque::new(),
            window: 3,
            printed_states: Vec::new(),
            printed_activity: None,
            silent: session.options.quiet || session.options.json,
            frame: 0,
        }
    }

    pub fn activity(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        if self.activity.back().map(|last| last == text).unwrap_or(false) {
            return;
        }
        self.activity.push_back(text.to_string());
        while self.activity.len() > 64 {
            self.activity.pop_front();
        }
        if !self.interactive && !self.enabled {
            // handled by draw in append mode
        }
    }

    /// Best-effort classification of a child output line.
    pub fn feed_line(&mut self, text: &str, stderr: bool, _theme: &Theme) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        // Nix progress chatter that adds no information.
        if text.starts_with("copying path '") && text.ends_with("'...") {
            // Keep a rolling line, but this is repetitive.
        }
        if text.starts_with("warning:") {
            self.activity(text);
            return;
        }
        if stderr || !text.starts_with("@nix ") {
            self.activity(text);
        }
    }

    pub fn draw(
        &mut self,
        theme: &Theme,
        transaction: &Transaction,
        progress: &[(String, Progress)],
        note: &str,
        force: bool,
    ) {
        if self.silent {
            return;
        }
        if self.interactive {
            if !force && self.last_draw.elapsed() < Duration::from_millis(90) {
                return;
            }
            self.last_draw = Instant::now();
            self.frame = self.frame.wrapping_add(1);

            // A single status line for the phase in flight, followed by a short
            // tail of real child output. No panels, no duplicate progress bars.
            let mut lines = Vec::new();
            let current = transaction
                .phases
                .iter()
                .find(|phase| phase.state == PhaseState::Running)
                .or_else(|| {
                    transaction
                        .phases
                        .iter()
                        .rev()
                        .find(|phase| matches!(phase.state, PhaseState::Failed | PhaseState::Complete))
                });
            let width = style::content_width().saturating_sub(8);
            if let Some(phase) = current {
                let marker = match phase.state {
                    PhaseState::Running => theme.primary(style::spinner(self.frame)),
                    PhaseState::Failed => theme.error("✗"),
                    _ => theme.ok("✓"),
                };
                let mut line = format!("  {marker}  {}", theme.bold(&phase.name));
                let elapsed = match phase.state {
                    PhaseState::Running => phase.started.map(|started| started.elapsed().as_secs()),
                    PhaseState::Complete => Some(phase.elapsed.as_secs()),
                    _ => None,
                };
                if let Some(seconds) = elapsed.filter(|seconds| *seconds > 0) {
                    line.push_str(&format!(
                        "  {}",
                        theme.faint(&crate::time::format_duration(seconds))
                    ));
                }
                lines.push(line);
            } else {
                lines.push(String::new());
            }

            let recent: Vec<&String> = self.activity.iter().rev().take(self.window).collect();
            let mut tail: Vec<String> = if recent.is_empty() {
                if note == "Preparing" || note.is_empty() {
                    Vec::new()
                } else {
                    vec![note.to_string()]
                }
            } else {
                recent.into_iter().rev().cloned().collect()
            };
            tail.truncate(self.window);
            for entry in &tail {
                lines.push(format!(
                    "      {}",
                    theme.faint(&style::truncate(entry, width))
                ));
            }
            for _ in tail.len()..self.window {
                lines.push(String::new());
            }
            self.render(&lines);
            self.printed_states = transaction.phases.iter().map(|phase| phase.state).collect();
            return;
        }

        // Append-only mode: print phase transitions and activity as they happen.
        if self.printed_states.is_empty() {
            self.printed_states = transaction
                .phases
                .iter()
                .map(|_| PhaseState::Waiting)
                .collect();
        }
        let total = transaction.phases.len();
        for (index, phase) in transaction.phases.iter().enumerate() {
            let previous = self
                .printed_states
                .get(index)
                .copied()
                .unwrap_or(PhaseState::Waiting);
            if phase.state != previous && phase.state != PhaseState::Waiting {
                println!(
                    "{}",
                    style::step_line(theme, index + 1, total, &phase.name, phase.state.key())
                );
            }
        }
        self.printed_states = transaction.phases.iter().map(|phase| phase.state).collect();
        if self.enabled {
            return;
        }
        // In append mode show only genuinely new activity lines.
        if force {
            if let Some(last) = self.activity.back() {
                if self.printed_activity.as_deref() != Some(last.as_str()) {
                    println!("    {}  {}", style::symbol("waiting", theme), theme.muted(last));
                    self.printed_activity = Some(last.clone());
                }
            }
        }
    }

    fn render(&mut self, lines: &[String]) {
        let mut out = io::stdout();
        if self.last_lines > 0 {
            let _ = write!(out, "\x1b[{}F", self.last_lines);
        }
        for line in lines {
            let _ = write!(out, "\x1b[2K{line}\n");
        }
        for _ in lines.len()..self.last_lines {
            let _ = write!(out, "\x1b[2K\n");
        }
        self.last_lines = lines.len();
        let _ = out.flush();
    }

    pub fn finish(&mut self) {
        if self.interactive && self.last_lines > 0 {
            let mut out = io::stdout();
            let _ = write!(out, "\x1b[{}F", self.last_lines);
            for _ in 0..self.last_lines {
                let _ = write!(out, "\x1b[2K\n");
            }
            let _ = write!(out, "\x1b[{}F", self.last_lines);
            let _ = out.flush();
            self.last_lines = 0;
        }
    }
}

pub enum Progress {
    Ratio(f64),
    Working(String),
}

pub fn phase_ratio(transaction: &Transaction) -> f64 {
    let total = transaction.phases.len();
    if total == 0 {
        return 0.0;
    }
    let done = transaction
        .phases
        .iter()
        .filter(|phase| {
            matches!(
                phase.state,
                PhaseState::Complete | PhaseState::Failed | PhaseState::Skipped
            )
        })
        .count();
    done as f64 / total as f64
}

/// Preflight `sudo` check. Prompting happens here, before the live block is
/// drawn, so the password prompt does not corrupt the in-place redraw.
pub fn ensure_sudo(session: &Session) -> Result<(), String> {
    if session.options.dry_run {
        return Ok(());
    }
    let status = std::process::Command::new("sudo")
        .arg("-v")
        .status()
        .map_err(|error| format!("could not run sudo: {error}"))?;
    if !status.success() {
        return Err("required privileges are not available".into());
    }
    Ok(())
}

pub fn command_line(spec: &exec::Spec) -> String {
    spec.display()
}
