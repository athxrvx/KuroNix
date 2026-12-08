// Nix and NixOS inspection helpers. Commands that stream builds live live in
// commands.rs; this module owns one-shot queries and parsing.

use crate::exec;
use crate::json::{self, Json};
use crate::model::PackageChange;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Generation {
    pub number: u64,
    pub date: String,
    pub version: String,
    pub kernel: String,
    pub revision: String,
    pub specialisations: Vec<String>,
    pub current: bool,
}

pub struct HomeGeneration {
    pub number: u64,
    pub date: String,
    pub current: bool,
    pub path: String,
}

#[derive(Default)]
pub struct Estimate {
    pub builds: Option<u64>,
    pub fetches: Option<u64>,
    pub download: Option<String>,
    pub unpacked: Option<String>,
    /// True when the dry-run command completed, so absent counts mean zero
    /// pending work rather than unknown data.
    pub valid: bool,
}

pub fn find_flake(start: &Path) -> Option<PathBuf> {
    let mut current = start.to_path_buf();
    loop {
        if current.join("flake.nix").is_file() {
            return Some(current);
        }
        if !current.pop() {
            return None;
        }
    }
}

pub fn flake_ref(directory: &Path) -> String {
    let absolute = std::fs::canonicalize(directory).unwrap_or_else(|_| directory.to_path_buf());
    format!("path:{}", absolute.display())
}

pub fn system_installable(profile: &str) -> String {
    format!("nixosConfigurations.{profile}.config.system.build.toplevel")
}

pub fn home_installable(profile: &str, user: &str) -> String {
    format!("nixosConfigurations.{profile}.config.home-manager.users.{user}.home.activationPackage")
}

pub fn eval_raw(directory: &Path, attr: &str) -> Result<String, String> {
    let installable = format!("{}#{attr}", flake_ref(directory));
    let output = Command::new("nix")
        .args(["eval", "--raw", &installable])
        .output()
        .map_err(|error| format!("could not run nix: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub fn eval_drv(directory: &Path, attr: &str) -> Result<String, String> {
    eval_raw(directory, &format!("{attr}.drvPath"))
}

pub fn system_generations() -> Result<Vec<Generation>, String> {
    let output = Command::new("nixos-rebuild")
        .args(["list-generations", "--json"])
        .output();
    let Ok(output) = output else {
        return Err("nixos-rebuild is not available".into());
    };
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let value = json::parse(&text).map_err(|error| format!("could not parse generations: {error}"))?;
    let items = value.as_array().ok_or("unexpected generations payload")?;
    let mut generations: Vec<Generation> = items
        .iter()
        .map(|item| Generation {
            number: item.get("generation").and_then(Json::as_u64).unwrap_or(0),
            date: item.get("date").and_then(Json::as_str).unwrap_or("Unknown").to_string(),
            version: item
                .get("nixosVersion")
                .and_then(Json::as_str)
                .unwrap_or("Unknown")
                .to_string(),
            kernel: item
                .get("kernelVersion")
                .and_then(Json::as_str)
                .unwrap_or("Unknown")
                .to_string(),
            revision: item
                .get("configurationRevision")
                .and_then(Json::as_str)
                .unwrap_or("Unknown")
                .to_string(),
            specialisations: item
                .get("specialisations")
                .and_then(Json::as_array)
                .map(|values| {
                    values
                        .iter()
                        .filter_map(|value| value.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            current: item.get("current").and_then(Json::as_bool).unwrap_or(false),
        })
        .collect();
    generations.sort_by(|left, right| right.number.cmp(&left.number));
    Ok(generations)
}

pub fn current_system_generation() -> Option<u64> {
    if let Ok(generations) = system_generations() {
        if let Some(generation) = generations.iter().find(|generation| generation.current) {
            return Some(generation.number);
        }
    }
    generation_from_link(&PathBuf::from("/nix/var/nix/profiles/system"))
}

fn generation_from_link(path: &Path) -> Option<u64> {
    let target = std::fs::read_link(path).ok()?;
    let name = target.file_name()?.to_string_lossy().into_owned();
    let digits = name.strip_prefix("system-")?.strip_suffix("-link")?;
    digits.parse().ok()
}

pub fn boot_default_generation() -> Option<u64> {
    // systemd-boot / lanzaboote.
    if let Ok(text) = std::fs::read_to_string("/boot/loader/loader.conf") {
        for line in text.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("default ") {
                let rest = rest.trim();
                if let Some(number) = rest
                    .trim_start_matches("nixos-generation-")
                    .trim_end_matches(".conf")
                    .parse::<u64>()
                    .ok()
                {
                    return Some(number);
                }
            }
        }
    }
    // Limine.
    for path in ["/boot/limine.conf", "/boot/EFI/limine/limine.conf"] {
        if let Ok(text) = std::fs::read_to_string(path) {
            for line in text.lines() {
                let line = line.trim();
                if let Some(start) = line.find("Generation ") {
                    let digits: String = line[start + 11..]
                        .chars()
                        .take_while(|ch| ch.is_ascii_digit())
                        .collect();
                    if let Ok(number) = digits.parse::<u64>() {
                        return Some(number);
                    }
                }
            }
        }
    }
    None
}

pub fn home_profile_path() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("nix/profiles/home-manager")
}

pub fn home_generations() -> Vec<HomeGeneration> {
    let profile = home_profile_path();
    let Some(directory) = profile.parent() else {
        return Vec::new();
    };
    let current = std::fs::read_link(&profile)
        .ok()
        .and_then(|target| target.file_name().map(|name| name.to_string_lossy().into_owned()));
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut generations = Vec::new();
    for entry in entries.filter_map(|entry| entry.ok()) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(number) = name
            .strip_prefix("home-manager-")
            .and_then(|rest| rest.strip_suffix("-link"))
            .and_then(|digits| digits.parse::<u64>().ok())
        else {
            continue;
        };
        let date = entry
            .metadata()
            .ok()
            .and_then(|metadata| metadata.modified().ok())
            .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| crate::time::format_epoch(duration.as_secs() as i64))
            .unwrap_or_else(|| "Unknown".into());
        let path = std::fs::read_link(entry.path())
            .map(|target| target.display().to_string())
            .unwrap_or_else(|_| "Unknown".into());
        generations.push(HomeGeneration {
            number,
            date,
            current: current.as_deref() == Some(name.as_str()),
            path,
        });
    }
    generations.sort_by(|left, right| right.number.cmp(&left.number));
    generations
}

pub fn current_home_generation() -> Option<u64> {
    home_generations()
        .into_iter()
        .find(|generation| generation.current)
        .map(|generation| generation.number)
}

pub fn active_system_path() -> Option<String> {
    std::fs::read_link("/run/current-system")
        .ok()
        .map(|path| path.display().to_string())
}

pub fn active_home_path() -> Option<String> {
    std::fs::read_link(home_profile_path())
        .ok()
        .map(|path| path.display().to_string())
}

pub fn dry_run(directory: &Path, attr: &str) -> Estimate {
    let installable = format!("{}#{attr}", flake_ref(directory));
    let output = Command::new("nix")
        .args(["build", "--dry-run", "--no-link", &installable])
        .output();
    let Ok(output) = output else {
        return Estimate::default();
    };
    let mut estimate = parse_estimate(&String::from_utf8_lossy(&output.stderr));
    estimate.valid = output.status.success();
    estimate
}

pub fn parse_estimate(text: &str) -> Estimate {
    let mut estimate = Estimate::default();
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("these ") {
            if rest.contains("will be fetched") {
                let count = rest
                    .split_whitespace()
                    .next()
                    .and_then(|value| value.parse::<u64>().ok());
                estimate.fetches = count;
                if let Some(open) = rest.find('(') {
                    let details = rest[open + 1..].trim_end_matches(')');
                    let mut parts = details.split(',');
                    if let Some(download) = parts.next() {
                        estimate.download = Some(download.trim().to_string());
                    }
                    if let Some(unpacked) = parts.next() {
                        estimate.unpacked = Some(
                            unpacked
                                .trim()
                                .trim_end_matches("unpacked")
                                .trim()
                                .to_string(),
                        );
                    }
                }
            } else if rest.contains("derivations will be built")
                || rest.contains("derivation will be built")
            {
                estimate.builds = rest
                    .split_whitespace()
                    .next()
                    .and_then(|value| value.parse::<u64>().ok());
            }
        }
    }
    estimate
}

pub fn df(path: &str) -> Option<(u64, u64)> {
    let output = Command::new("df")
        .args(["-B1", "--output=used,avail"])
        .arg(path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().nth(1)?;
    let mut parts = line.split_whitespace();
    let used = parts.next()?.parse::<u64>().ok()?;
    let available = parts.next()?.parse::<u64>().ok()?;
    Some((used, available))
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} {}", bytes, UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub fn closure_diff(before: &str, after: &str) -> Vec<PackageChange> {
    if before == after {
        return Vec::new();
    }
    let output = Command::new("nix")
        .args(["store", "diff-closures", before, after])
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    parse_closure_diff(&String::from_utf8_lossy(&output.stdout))
}

pub fn parse_closure_diff(text: &str) -> Vec<PackageChange> {
    let mut changes = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((name, versions)) = line.split_once(": ") else {
            continue;
        };
        let Some((from, rest)) = versions.split_once(" → ") else {
            continue;
        };
        let (to, size) = match rest.find(" (") {
            Some(index) => (
                rest[..index].trim(),
                rest[index + 2..].trim_end_matches(')').to_string(),
            ),
            None => (rest.trim(), String::new()),
        };
        let kind = if from == "∅" {
            "INSTALL"
        } else if to == "∅" {
            "REMOVE"
        } else {
            "UPGRADE"
        };
        changes.push(PackageChange {
            name: name.trim().to_string(),
            from: from.trim().to_string(),
            to: to.trim().to_string(),
            kind,
            size,
        });
    }
    changes
        .into_iter()
        .filter(|change| !change.name.is_empty())
        .collect()
}

pub fn flake_lock_revs(directory: &Path) -> BTreeMap<String, String> {
    let Ok(text) = std::fs::read_to_string(directory.join("flake.lock")) else {
        return BTreeMap::new();
    };
    let Ok(value) = json::parse(&text) else {
        return BTreeMap::new();
    };
    let mut revs = BTreeMap::new();
    let Some(nodes) = value.get("nodes").and_then(Json::as_object) else {
        return revs;
    };
    for (name, node) in nodes {
        if name == "root" {
            continue;
        }
        let locked = node.get("locked");
        let label = locked
            .and_then(|locked| locked.get("rev"))
            .and_then(Json::as_str)
            .map(|rev| rev.chars().take(7).collect::<String>())
            .or_else(|| {
                locked
                    .and_then(|locked| locked.get("path"))
                    .and_then(Json::as_str)
                    .map(str::to_string)
            })
            .or_else(|| {
                locked
                    .and_then(|locked| locked.get("narHash"))
                    .and_then(Json::as_str)
                    .map(|hash| hash.chars().skip(7).take(7).collect::<String>())
            })
            .unwrap_or_else(|| "Unknown".into());
        revs.insert(name.clone(), label);
    }
    revs
}

pub fn flake_inputs(directory: &Path) -> Vec<(String, String)> {
    flake_lock_revs(directory)
        .into_iter()
        .map(|(name, rev)| (name, rev))
        .collect()
}

pub fn systemd_state() -> String {
    exec::capture("systemctl", &["is-system-running"])
        .map(|outcome| outcome.stdout.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "Unknown".into())
}

pub fn home_service_state(user: &str) -> String {
    exec::capture("systemctl", &["is-active", &format!("home-manager-{user}.service")])
        .map(|outcome| outcome.stdout.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "Unknown".into())
}

pub fn store_available() -> bool {
    Path::new("/nix/store").is_dir()
}
