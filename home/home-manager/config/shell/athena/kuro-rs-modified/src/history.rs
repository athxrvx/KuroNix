// Persistent transaction history. Records live under
// $XDG_STATE_HOME/kuro/transactions/<id>/ as JSON plus per-phase log files.

use crate::json::{self, Json};
use crate::model::{Diagnostic, Operation, Phase, PhaseState, Transaction};
use crate::time;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub struct Store {
    pub root: PathBuf,
}

#[derive(Clone)]
pub struct Record {
    pub id: String,
    pub operation: String,
    pub host: String,
    pub user: String,
    pub flake: String,
    pub started: i64,
    pub finished: Option<i64>,
    pub success: bool,
    pub generation_before: Option<u64>,
    pub generation_after: Option<u64>,
    pub warnings: Vec<String>,
    pub phases: Vec<(String, String, String, u64)>, // key, name, state, millis
    pub summary: Vec<(String, String)>,
    pub error: Option<Diagnostic>,
}

impl Store {
    pub fn discover() -> Self {
        let base = std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        let root = base.join("kuro");
        let _ = fs::create_dir_all(root.join("transactions"));
        Self { root }
    }

    fn counter_path(&self) -> PathBuf {
        self.root.join("next-id")
    }

    pub fn allocate(&self) -> (String, PathBuf) {
        let start = fs::read_to_string(self.counter_path())
            .ok()
            .and_then(|text| text.trim().trim_start_matches("K-").parse::<u64>().ok())
            .unwrap_or(1);
        for number in start..start + 10_000 {
            let id = format!("K-{number:06}");
            let directory = self.root.join("transactions").join(&id);
            if fs::create_dir(&directory).is_ok() {
                let _ = fs::write(self.counter_path(), format!("{}\n", number + 1));
                let _ = fs::create_dir_all(directory.join("logs"));
                return (id, directory);
            }
        }
        let id = format!("K-{}", time::now());
        let directory = self.root.join("transactions").join(&id);
        let _ = fs::create_dir_all(directory.join("logs"));
        (id, directory)
    }

    pub fn directory(&self, id: &str) -> PathBuf {
        self.root.join("transactions").join(id)
    }

    pub fn save(&self, transaction: &Transaction) {
        let directory = self.directory(&transaction.id);
        let _ = fs::create_dir_all(directory.join("logs"));

        let phases: Vec<Json> = transaction
            .phases
            .iter()
            .map(|phase| {
                Json::Object(vec![
                    ("key".into(), Json::String(phase.key.clone())),
                    ("name".into(), Json::String(phase.name.clone())),
                    ("state".into(), Json::String(phase.state.key().into())),
                    (
                        "millis".into(),
                        Json::Number(phase.elapsed.as_millis() as f64),
                    ),
                ])
            })
            .collect();

        let summary: Vec<Json> = transaction
            .summary
            .iter()
            .map(|(label, value)| {
                Json::Array(vec![Json::String(label.clone()), Json::String(value.clone())])
            })
            .collect();

        let warnings: Vec<Json> = transaction
            .warnings
            .iter()
            .map(|value| Json::String(value.clone()))
            .collect();

        let error = match &transaction.error {
            Some(diagnostic) => Json::Object(vec![
                ("code".into(), Json::String(diagnostic.code.clone())),
                ("summary".into(), Json::String(diagnostic.summary.clone())),
                ("reason".into(), Json::String(diagnostic.reason.clone())),
                (
                    "state".into(),
                    Json::Array(
                        diagnostic
                            .state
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
                (
                    "recovery".into(),
                    Json::Array(
                        diagnostic
                            .recovery
                            .iter()
                            .map(|value| Json::String(value.clone()))
                            .collect(),
                    ),
                ),
            ]),
            None => Json::Null,
        };

        let document = Json::Object(vec![
            ("id".into(), Json::String(transaction.id.clone())),
            (
                "operation".into(),
                Json::String(transaction.operation.slug().into()),
            ),
            ("host".into(), Json::String(transaction.host.clone())),
            ("user".into(), Json::String(transaction.user.clone())),
            ("flake".into(), Json::String(transaction.flake.clone())),
            ("started".into(), Json::Number(transaction.started_epoch as f64)),
            (
                "finished".into(),
                transaction
                    .finished_epoch
                    .map(|value| Json::Number(value as f64))
                    .unwrap_or(Json::Null),
            ),
            ("success".into(), Json::Bool(transaction.success)),
            (
                "generation_before".into(),
                option_number(transaction.generation_before),
            ),
            (
                "generation_target".into(),
                option_number(transaction.generation_target),
            ),
            (
                "generation_after".into(),
                option_number(transaction.generation_after),
            ),
            ("phases".into(), Json::Array(phases)),
            ("summary".into(), Json::Array(summary)),
            ("warnings".into(), Json::Array(warnings)),
            ("error".into(), error),
        ]);
        let _ = fs::write(directory.join("meta.json"), document.render(Some(2)) + "\n");
    }

    pub fn list(&self) -> Vec<Record> {
        let directory = self.root.join("transactions");
        let Ok(entries) = fs::read_dir(&directory) else {
            return Vec::new();
        };
        let mut records: Vec<Record> = entries
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.path().is_dir())
            .filter_map(|entry| {
                let id = entry.file_name().to_string_lossy().into_owned();
                self.load(&id)
            })
            .collect();
        records.sort_by(|left, right| right.id.cmp(&left.id));
        records
    }

    pub fn load(&self, id: &str) -> Option<Record> {
        let path = self.directory(id).join("meta.json");
        let text = fs::read_to_string(path).ok()?;
        parse_record(&text).ok()
    }

    pub fn open_log(&self, id: &str, phase: &str) -> Option<File> {
        let directory = self.directory(id).join("logs");
        let _ = fs::create_dir_all(&directory);
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(directory.join(format!("{phase}.log")))
            .ok()
    }

    pub fn log_phases(&self, id: &str) -> Vec<String> {
        let directory = self.directory(id).join("logs");
        let Ok(entries) = fs::read_dir(&directory) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .filter_map(|entry| entry.ok())
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                name.strip_suffix(".log").map(|value| value.to_string())
            })
            .collect();
        names.sort();
        names
    }

    pub fn read_log(&self, id: &str, phase: &str) -> Option<String> {
        let path = self.directory(id).join("logs").join(format!("{phase}.log"));
        let mut text = String::new();
        File::open(path).ok()?.read_to_string(&mut text).ok()?;
        Some(text)
    }

    pub fn log_path(&self, id: &str, phase: &str) -> PathBuf {
        self.directory(id).join("logs").join(format!("{phase}.log"))
    }

    pub fn latest(&self) -> Option<Record> {
        self.list().into_iter().next()
    }

    pub fn prune(&self, keep: usize) {
        let records = self.list();
        for record in records.into_iter().skip(keep) {
            let _ = fs::remove_dir_all(self.directory(&record.id));
        }
    }
}

fn option_number(value: Option<u64>) -> Json {
    value
        .map(|number| Json::Number(number as f64))
        .unwrap_or(Json::Null)
}

fn parse_record(text: &str) -> Result<Record, String> {
    let value = json::parse(text)?;
    let get_string = |key: &str| {
        value
            .get(key)
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let get_number = |key: &str| value.get(key).and_then(Json::as_u64);
    let phases = value
        .get("phases")
        .and_then(Json::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    (
                        item.get("key").and_then(Json::as_str).unwrap_or_default().to_string(),
                        item.get("name").and_then(Json::as_str).unwrap_or_default().to_string(),
                        item.get("state").and_then(Json::as_str).unwrap_or_default().to_string(),
                        item.get("millis").and_then(Json::as_u64).unwrap_or(0),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let summary = value
        .get("summary")
        .and_then(Json::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let pair = item.as_array()?;
                    Some((
                        pair.first()?.as_str()?.to_string(),
                        pair.get(1)?.as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let warnings = value
        .get("warnings")
        .and_then(Json::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let error = value.get("error").filter(|item| **item != Json::Null).map(|item| {
        Diagnostic {
            code: item.get("code").and_then(Json::as_str).unwrap_or_default().to_string(),
            summary: item.get("summary").and_then(Json::as_str).unwrap_or_default().to_string(),
            reason: item.get("reason").and_then(Json::as_str).unwrap_or_default().to_string(),
            state: item
                .get("state")
                .and_then(Json::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|pair| {
                            let pair = pair.as_array()?;
                            Some((
                                pair.first()?.as_str()?.to_string(),
                                pair.get(1)?.as_str()?.to_string(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default(),
            recovery: item
                .get("recovery")
                .and_then(Json::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
        }
    });
    Ok(Record {
        id: get_string("id"),
        operation: get_string("operation"),
        host: get_string("host"),
        user: get_string("user"),
        flake: get_string("flake"),
        started: get_number("started").unwrap_or(0) as i64,
        finished: get_number("finished").map(|value| value as i64),
        success: value.get("success").and_then(Json::as_bool).unwrap_or(false),
        generation_before: get_number("generation_before"),
        generation_after: get_number("generation_after"),
        warnings,
        phases,
        summary,
        error,
    })
}

impl Record {
    pub fn duration_seconds(&self) -> u64 {
        match self.finished {
            Some(end) => (end - self.started).max(0) as u64,
            None => (time::now() - self.started).max(0) as u64,
        }
    }

    pub fn operation_title(&self) -> &'static str {
        Operation::from_slug(&self.operation)
            .map(Operation::title)
            .unwrap_or("Transaction")
    }

    pub fn phase_state(&self, key: &str) -> PhaseState {
        self.phases
            .iter()
            .find(|(phase_key, _, _, _)| phase_key == key)
            .map(|(_, _, state, _)| PhaseState::from_key(state))
            .unwrap_or(PhaseState::Waiting)
    }
}

/// Capture a phase's lines to disk while a command runs.
pub struct PhaseLog {
    file: Option<File>,
}

impl PhaseLog {
    pub fn new(store: &Store, id: &str, phase: &str) -> Self {
        Self {
            file: store.open_log(id, phase),
        }
    }

    pub fn line(&mut self, text: &str) {
        if let Some(file) = &mut self.file {
            let _ = writeln!(file, "{text}");
            let _ = file.flush();
        }
    }
}

pub fn attach_phases(transaction: &mut Transaction, keys: &[(&str, &str)]) {
    for (key, name) in keys {
        let _ = PhaseState::Waiting;
        transaction
            .phases
            .push(Phase::new(key, name));
    }
}

pub fn clear_directory(path: &Path) {
    let _ = fs::remove_dir_all(path);
    let _ = fs::create_dir_all(path);
}
