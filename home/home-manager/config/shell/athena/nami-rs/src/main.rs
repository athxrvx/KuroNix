use std::env;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

const HELP: &str = r#"nami — fzf devShell launcher for the Kuro flake

Usage: nami [OPTION...] [GROUP...]

With no groups, nami opens fzf and lets you pick one or more groups.
Named groups are combined into a single shell, so you can mix toolchains.

Options:
  -l, --list    Print the available groups and exit
  -h, --help    Show this help

Environment:
  NAMI_FLAKE    Flake directory (default: KURO_FLAKE or ~/.config/nixconfig)

Examples:
  nami                  # pick with fzf
  nami rust c           # Rust + C/C++ toolchains in one shell
  nami all              # every group
  nami --list
"#;

fn main() {
    if let Err(err) = run() {
        eprintln!("nami: {err}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let raw: Vec<String> = env::args().skip(1).collect();

    if raw.iter().any(|arg| arg == "-h" || arg == "--help") {
        print!("{HELP}");
        return Ok(());
    }

    let flake = flake_dir();
    let packages = format!("{flake}/home/home-manager/envs/packages.nix");

    if !Path::new(&packages).is_file() {
        return Err(format!("devShell groups not found at {packages}"));
    }

    let names = group_names(&flake, &packages)?;
    if names.is_empty() {
        return Err("no devShell groups found".to_string());
    }

    if raw.iter().any(|arg| arg == "-l" || arg == "--list") {
        for name in &names {
            println!("{name}");
        }
        return Ok(());
    }

    let mut selected = raw;

    if selected.is_empty() {
        selected = pick_groups(&names)?;
    }

    if selected.is_empty() {
        return Ok(());
    }

    if selected.iter().any(|name| name == "all" || name == "default") {
        selected = names.clone();
    }

    for name in &selected {
        if !names.iter().any(|known| known == name) {
            return Err(format!(
                "unknown devShell group '{name}'. Available: {}",
                names.join(", ")
            ));
        }
    }

    selected.sort();
    selected.dedup();

    let refs = selected
        .iter()
        .map(|name| format!("groups.{name}"))
        .collect::<Vec<_>>()
        .join(" ");

    let shell_expr = format!(
        r#"let
  flake = builtins.getFlake "path:{flake}";
  pkgs = flake.inputs.nixpkgs.legacyPackages.${{builtins.currentSystem}};
  groups = import {packages} {{ inherit pkgs; }};
in
pkgs.mkShell {{
  packages = builtins.concatLists [ {refs} ];
}}"#,
        flake = nix_quote(&flake),
        packages = nix_quote(&packages),
        refs = refs,
    );

    let shell = interactive_shell();

    eprintln!("nami: entering {}", selected.join(" + "));

    let status = Command::new("nix")
        .arg("develop")
        .arg("--impure")
        .arg("--expr")
        .arg(&shell_expr)
        .arg("--command")
        .arg(&shell)
        .status()
        .map_err(|err| format!("failed to run nix develop: {err}"))?;

    std::process::exit(status.code().unwrap_or(1));
}

fn flake_dir() -> String {
    env::var("NAMI_FLAKE")
        .or_else(|_| env::var("KURO_FLAKE"))
        .unwrap_or_else(|_| {
            let home = env::var("HOME").unwrap_or_else(|_| ".".to_string());
            format!("{home}/.config/nixconfig")
        })
}

fn interactive_shell() -> String {
    match env::var("SHELL") {
        Ok(shell) if !shell.trim().is_empty() && Path::new(&shell).is_file() => shell,
        _ => "bash".to_string(),
    }
}

fn group_names(flake: &str, packages: &str) -> Result<Vec<String>, String> {
    let expr = format!(
        r#"let
  flake = builtins.getFlake "path:{flake}";
  pkgs = flake.inputs.nixpkgs.legacyPackages.${{builtins.currentSystem}};
  groups = import {packages} {{ inherit pkgs; }};
in builtins.concatStringsSep "\n" (builtins.attrNames groups)"#,
        flake = nix_quote(flake),
        packages = nix_quote(packages),
    );

    let output = Command::new("nix")
        .arg("eval")
        .arg("--raw")
        .arg("--impure")
        .arg("--expr")
        .arg(&expr)
        .output()
        .map_err(|err| format!("failed to run nix eval: {err}"))?;

    if !output.status.success() {
        return Err(format!(
            "nix eval failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }

    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect())
}

fn pick_groups(names: &[String]) -> Result<Vec<String>, String> {
    let mut child = Command::new("fzf")
        .args([
            "--multi",
            "--prompt",
            "nami> ",
            "--header",
            "Select devShell groups (TAB to multi-select, ENTER to confirm)",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|err| format!("failed to run fzf: {err}"))?;

    {
        let stdin = child
            .stdin
            .as_mut()
            .ok_or_else(|| "fzf stdin is unavailable".to_string())?;
        writeln!(stdin, "all").map_err(|err| format!("failed to write to fzf: {err}"))?;
        for name in names {
            writeln!(stdin, "{name}").map_err(|err| format!("failed to write to fzf: {err}"))?;
        }
    }

    let output = child
        .wait_with_output()
        .map_err(|err| format!("failed to wait for fzf: {err}"))?;

    if !output.status.success() {
        return Ok(Vec::new());
    }

    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect())
}

fn nix_quote(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace("${", "\\${")
}
