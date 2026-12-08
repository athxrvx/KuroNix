// Configuration change detection through Git.

use crate::json::{self, Json};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Default)]
pub struct Changes {
    pub is_repo: bool,
    pub modified: Vec<String>,
    pub added: Vec<String>,
    pub deleted: Vec<String>,
    pub untracked: Vec<String>,
}

impl Changes {
    pub fn paths(&self) -> impl Iterator<Item = &String> {
        self.modified
            .iter()
            .chain(self.added.iter())
            .chain(self.deleted.iter())
            .chain(self.untracked.iter())
    }

    pub fn total(&self) -> usize {
        self.modified.len() + self.added.len() + self.deleted.len() + self.untracked.len()
    }

    pub fn is_clean(&self) -> bool {
        self.total() == 0
    }
}

pub fn inspect(directory: &Path) -> Changes {
    let mut changes = Changes::default();
    let inside = Command::new("git")
        .args(["-C"])
        .arg(directory)
        .args(["rev-parse", "--is-inside-work-tree"])
        .output();
    let Ok(inside) = inside else {
        return changes;
    };
    if !inside.status.success() {
        return changes;
    }
    changes.is_repo = true;

    let output = Command::new("git")
        .args(["-C"])
        .arg(directory)
        .args(["status", "--porcelain=v1", "-z", "--untracked-files=normal"])
        .output();
    let Ok(output) = output else {
        return changes;
    };
    if !output.status.success() {
        return changes;
    }

    let text = String::from_utf8_lossy(&output.stdout);
    let mut fields = text.split('\0');
    while let Some(entry) = fields.next() {
        if entry.len() < 3 {
            continue;
        }
        let bytes = entry.as_bytes();
        let index = bytes[0] as char;
        let worktree = bytes[1] as char;
        let path = entry[3..].trim_start_matches("./").to_string();
        if path.is_empty() {
            continue;
        }
        // Renames/copies store the source as the next NUL field.
        if index == 'R' || index == 'C' || worktree == 'R' || worktree == 'C' {
            let _ = fields.next();
        }
        if path.starts_with(".git/") || path == ".git" {
            continue;
        }
        if index == '?' || worktree == '?' {
            changes.untracked.push(path);
        } else if index == 'A' || worktree == 'A' {
            changes.added.push(path);
        } else if index == 'D' || worktree == 'D' {
            changes.deleted.push(path);
        } else {
            changes.modified.push(path);
        }
    }
    changes.modified.sort();
    changes.added.sort();
    changes.deleted.sort();
    changes.untracked.sort();
    changes
}

// ── synced baseline ────────────────────────────────────────────────────────
//
// Kuro tracks the working-tree state that was actually activated by the last
// successful sync/switch/home. Files whose content has not changed since then
// are already part of the active generation, so previews omit them.

fn is_home_path(path: &str) -> bool {
    path.starts_with("home/") || path == "flake.nix" || path == "flake.lock"
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn fingerprint(directory: &Path, path: &str) -> String {
    let full = directory.join(path);
    let Ok(meta) = std::fs::symlink_metadata(&full) else {
        return "absent".into();
    };
    if meta.file_type().is_symlink() {
        return match std::fs::read_link(&full) {
            Ok(target) => format!("link:{}", target.display()),
            Err(_) => "link".into(),
        };
    }
    if meta.is_dir() {
        return "dir".into();
    }
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|value| value.as_nanos())
        .unwrap_or(0);
    if meta.len() <= 1_048_576 {
        if let Ok(bytes) = std::fs::read(&full) {
            return format!("{}:{:016x}", bytes.len(), fnv1a(&bytes));
        }
    }
    format!("{}:{}", meta.len(), modified)
}

fn baseline_path(root: &Path, scope: &str) -> PathBuf {
    root.join(format!("synced-{scope}.json"))
}

pub fn load_baseline(root: &Path, scope: &str) -> HashMap<String, String> {
    let Ok(text) = std::fs::read_to_string(baseline_path(root, scope)) else {
        return HashMap::new();
    };
    let Ok(Json::Object(entries)) = json::parse(&text) else {
        return HashMap::new();
    };
    entries
        .into_iter()
        .filter_map(|(path, value)| value.as_str().map(|fingerprint| (path, fingerprint.to_string())))
        .collect()
}

pub fn save_baseline(root: &Path, scope: &str, directory: &Path, changes: &Changes, home_only: bool) {
    let mut entries = BTreeMap::new();
    for path in changes.paths() {
        if home_only && !is_home_path(path) {
            continue;
        }
        entries.insert(path.clone(), fingerprint(directory, path));
    }
    let value = Json::Object(
        entries
            .into_iter()
            .map(|(path, print)| (path, Json::String(print)))
            .collect(),
    );
    let _ = std::fs::write(baseline_path(root, scope), value.render(None));
}

/// Drop entries that match the baseline recorded at the last successful sync.
pub fn pending(
    directory: &Path,
    changes: &Changes,
    baseline: &HashMap<String, String>,
    home_only: bool,
) -> (Changes, usize) {
    let mut visible = Changes {
        is_repo: changes.is_repo,
        ..Changes::default()
    };
    let mut hidden = 0usize;
    let mut keep = |paths: &[String], target: &mut Vec<String>| {
        for path in paths {
            if home_only && !is_home_path(path) {
                continue;
            }
            match baseline.get(path) {
                Some(known) if *known == fingerprint(directory, path) => hidden += 1,
                _ => target.push(path.clone()),
            }
        }
    };
    keep(&changes.modified, &mut visible.modified);
    keep(&changes.added, &mut visible.added);
    keep(&changes.deleted, &mut visible.deleted);
    keep(&changes.untracked, &mut visible.untracked);
    (visible, hidden)
}
