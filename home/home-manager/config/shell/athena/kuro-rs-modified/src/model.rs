// Shared transaction data model. Every command that changes the system builds
// one of these so execution, history and `--json` output agree.

use crate::time;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Operation {
    Sync,
    Home,
    Switch,
    Boot,
    Test,
    Build,
    Rollback,
    Cleanup,
    Update,
    Validate,
    Generations,
    History,
    Logs,
    Status,
}

impl Operation {
    pub fn slug(self) -> &'static str {
        match self {
            Operation::Sync => "sync",
            Operation::Home => "home",
            Operation::Switch => "switch",
            Operation::Boot => "boot",
            Operation::Test => "test",
            Operation::Build => "build",
            Operation::Rollback => "rollback",
            Operation::Cleanup => "cleanup",
            Operation::Update => "update",
            Operation::Validate => "validate",
            Operation::Generations => "generations",
            Operation::History => "history",
            Operation::Logs => "logs",
            Operation::Status => "status",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Operation::Sync => "System Synchronisation",
            Operation::Home => "Home Manager",
            Operation::Switch => "System Switch",
            Operation::Boot => "Boot Generation",
            Operation::Test => "Temporary System Test",
            Operation::Build => "System Build",
            Operation::Rollback => "Rollback Manager",
            Operation::Cleanup => "System Cleanup",
            Operation::Update => "Flake Input Manager",
            Operation::Validate => "Configuration Validation",
            Operation::Generations => "Generation Manager",
            Operation::History => "Transaction History",
            Operation::Logs => "Transaction Logs",
            Operation::Status => "System Status",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        Some(match slug {
            "sync" => Operation::Sync,
            "home" => Operation::Home,
            "switch" => Operation::Switch,
            "boot" => Operation::Boot,
            "test" => Operation::Test,
            "build" => Operation::Build,
            "rollback" => Operation::Rollback,
            "cleanup" => Operation::Cleanup,
            "update" => Operation::Update,
            "validate" => Operation::Validate,
            "generations" => Operation::Generations,
            "history" => Operation::History,
            "logs" => Operation::Logs,
            "status" => Operation::Status,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PhaseState {
    Waiting,
    Running,
    Complete,
    Failed,
    Skipped,
    Cancelled,
}

impl PhaseState {
    pub fn key(self) -> &'static str {
        match self {
            PhaseState::Waiting => "waiting",
            PhaseState::Running => "running",
            PhaseState::Complete => "complete",
            PhaseState::Failed => "failed",
            PhaseState::Skipped => "skipped",
            PhaseState::Cancelled => "cancelled",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "running" => PhaseState::Running,
            "complete" => PhaseState::Complete,
            "failed" => PhaseState::Failed,
            "skipped" => PhaseState::Skipped,
            "cancelled" => PhaseState::Cancelled,
            _ => PhaseState::Waiting,
        }
    }
}

pub struct Phase {
    pub name: String,
    pub key: String,
    pub state: PhaseState,
    pub started: Option<Instant>,
    pub elapsed: Duration,
}

impl Phase {
    pub fn new(key: &str, name: &str) -> Self {
        Self {
            name: name.to_string(),
            key: key.to_string(),
            state: PhaseState::Waiting,
            started: None,
            elapsed: Duration::ZERO,
        }
    }

    pub fn start(&mut self) {
        if self.state == PhaseState::Waiting {
            self.state = PhaseState::Running;
            self.started = Some(Instant::now());
        }
    }

    pub fn finish(&mut self, state: PhaseState) {
        if let Some(started) = self.started.take() {
            self.elapsed += started.elapsed();
        }
        self.state = state;
    }
}

#[derive(Clone)]
pub struct PackageChange {
    pub name: String,
    pub from: String,
    pub to: String,
    pub kind: &'static str, // INSTALL, UPGRADE, REMOVE, DOWNGRADE
    pub size: String,
}

pub struct ResourceEstimate {
    pub download: Option<String>,
    pub builds: Option<u64>,
    pub fetches: Option<u64>,
    pub store_before: Option<u64>,
    pub store_after: Option<u64>,
    pub available: Option<String>,
}

impl Default for ResourceEstimate {
    fn default() -> Self {
        Self {
            download: None,
            builds: None,
            fetches: None,
            store_before: None,
            store_after: None,
            available: None,
        }
    }
}

#[derive(Clone)]
pub struct Diagnostic {
    pub code: String,
    pub summary: String,
    pub reason: String,
    pub state: Vec<(String, String)>,
    pub recovery: Vec<String>,
}

pub struct Transaction {
    pub id: String,
    pub operation: Operation,
    pub host: String,
    pub user: String,
    pub flake: String,
    pub started_epoch: i64,
    pub finished_epoch: Option<i64>,
    pub generation_before: Option<u64>,
    pub generation_target: Option<u64>,
    pub generation_after: Option<u64>,
    pub phases: Vec<Phase>,
    pub warnings: Vec<String>,
    pub error: Option<Diagnostic>,
    pub summary: Vec<(String, String)>,
    pub success: bool,
}

impl Transaction {
    pub fn new(operation: Operation, host: &str, user: &str, flake: &str) -> Self {
        Self {
            id: String::new(),
            operation,
            host: host.to_string(),
            user: user.to_string(),
            flake: flake.to_string(),
            started_epoch: time::now(),
            finished_epoch: None,
            generation_before: None,
            generation_target: None,
            generation_after: None,
            phases: Vec::new(),
            warnings: Vec::new(),
            error: None,
            summary: Vec::new(),
            success: false,
        }
    }

    pub fn add_phase(&mut self, key: &str, name: &str) {
        self.phases.push(Phase::new(key, name));
    }

    pub fn phase(&mut self, key: &str) -> Option<&mut Phase> {
        self.phases.iter_mut().find(|phase| phase.key == key)
    }

    pub fn start(&mut self, key: &str) {
        if let Some(phase) = self.phase(key) {
            phase.start();
        }
    }

    pub fn finish_phase(&mut self, key: &str, state: PhaseState) {
        if let Some(phase) = self.phase(key) {
            phase.finish(state);
        }
    }

    pub fn phase_state(&self, key: &str) -> PhaseState {
        self.phases
            .iter()
            .find(|phase| phase.key == key)
            .map(|phase| phase.state)
            .unwrap_or(PhaseState::Waiting)
    }

    pub fn duration(&self) -> Duration {
        match self.finished_epoch {
            Some(end) => Duration::from_secs((end - self.started_epoch).max(0) as u64),
            None => Duration::from_secs((time::now() - self.started_epoch).max(0) as u64),
        }
    }

    pub fn note(&mut self, label: &str, value: &str) {
        self.summary.push((label.to_string(), value.to_string()));
    }
}

pub fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .unwrap_or_else(|| "unknown".into())
}

pub fn username() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .unwrap_or_else(|_| "user".into())
}
