mod commands;
mod exec;
mod git;
mod history;
mod json;
mod menu;
mod model;
mod nix;
mod style;
mod time;
mod ui;

use crate::ui::{Options, Session};
use std::ffi::OsString;
use std::path::PathBuf;

pub const VERSION: &str = "2.1.0";

const HELP: &str = r#"KURO
System management, made readable.

Usage: kuro [OPTIONS] COMMAND [ARGS...]

Global options:
  -n, --dry-run        Preview without applying changes
  -v, --verbose        Show commands as they run
  -q, --quiet          Suppress non-essential output
  -y, --yes            Confirm eligible prompts automatically
      --json           Machine-readable output
      --keep-going     Continue independent safe operations
      --no-banner      Hide the application banner
      --no-color       Disable terminal colours
  -f, --flake PATH     Use a specific flake directory
  -p, --profile NAME   Select a NixOS profile (default: athena)
      --user NAME      Home Manager username (default: $USER)
  -h, --help           Show this help
  -V, --version        Show the Kuro version

System:
  sync [PROFILE]             Build and activate NixOS + integrated Home Manager
  switch, s [PROFILE]        Build and activate the NixOS system
  boot, bt [PROFILE]         Prepare the boot generation without switching
  test [PROFILE]             Activate temporarily until reboot
  build, b [PROFILE]         Build the system closure without activation
  home [PROFILE]             Build and activate Home Manager only
  validate, check            Diagnose the configuration
  status                     Inspect current system and configuration state

Generations:
  generations [system|home|all] [--details ID]
                             Browse generations
  rollback, rb [GENERATION]  Restore an existing system generation
  cleanup [--keep COUNT]     Remove old generations and garbage collect
  gc [--system]              Collect unreachable store paths

Flake:
  update, pull [INPUT...]    Update flake inputs (never rebuilds)

History:
  history [--details ID]     Browse previous transactions
  logs [ID] [--phase NAME] [--follow]
                             Inspect stored transaction logs

Environments:
  shell PACKAGE...           Enter a temporary package environment
  run PACKAGE [ARGS...]      Run a package without installing it
  fhs [COMMAND...]           Enter an FHS-compatible environment

Utilities:
  menu                       Open the interactive Command Center
  search QUERY               Search Nixpkgs
  doctor                     Check the local setup and dependencies
  info                       Show flake and tool information
  path                       Print the detected flake directory
  edit [FILE]                Open the flake or a file in it
  jump [GENERATION|--pick]   Switch Home Manager generation
  profile, pr                List available profiles
  completions zsh|fish       Print shell completions

Environment:
  KURO_FLAKE      Configuration flake directory (default ~/.config/nixconfig)
  KURO_PROFILE    Default system profile (athena)
  KURO_USER       Home Manager username

Examples:
  kuro sync
  kuro --dry-run sync
  kuro status --json
  kuro generations --details 9
  kuro rollback
  kuro cleanup --keep 5
  kuro update nixpkgs
  kuro logs K-000012 --phase build --follow
  kuro shell rustc cargo
  kuro menu
"#;

fn main() {
    let mut options = Options {
        profile: std::env::var("KURO_PROFILE").unwrap_or_else(|_| "athena".into()),
        user: std::env::var("KURO_USER")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "user".into()),
        flake: std::env::var_os("KURO_FLAKE").map(PathBuf::from),
        ..Options::default()
    };

    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let mut command: Option<String> = None;
    let mut rest: Vec<OsString> = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let value = args[index].to_string_lossy().into_owned();
        // After a command is chosen, short `-f` and `-p` belong to that
        // command (e.g. `logs -f`, `logs -p build`); their long forms stay
        // global.
        let short_is_global = command.is_none();
        match value.as_str() {
            "-n" | "--dry-run" => options.dry_run = true,
            "-v" | "--verbose" => options.verbose = true,
            "-q" | "--quiet" => options.quiet = true,
            "-y" | "--yes" => options.yes = true,
            "--json" => options.json = true,
            "--keep-going" => options.keep_going = true,
            "--no-banner" => options.no_banner = true,
            "--no-color" => options.no_color = true,
            "-f" | "--flake" if short_is_global => {
                index += 1;
                let Some(path) = args.get(index) else {
                    fail_plain("--flake requires a path");
                };
                options.flake = Some(PathBuf::from(path));
            }
            "-p" | "--profile" if short_is_global => {
                index += 1;
                let Some(profile) = args.get(index) else {
                    fail_plain("--profile requires a name");
                };
                options.profile = profile.to_string_lossy().into_owned();
            }
            "--user" => {
                index += 1;
                let Some(user) = args.get(index) else {
                    fail_plain("--user requires a name");
                };
                options.user = user.to_string_lossy().into_owned();
            }
            "-h" | "--help" => {
                print_help(&options);
                return;
            }
            "-V" | "--version" => {
                println!("kuro {VERSION}");
                return;
            }
            value if value.starts_with('-') && command.is_none() => {
                fail_plain(&format!("unknown option '{value}'"));
            }
            value => {
                if command.is_none() {
                    command = Some(value.to_string());
                } else {
                    rest.push(args[index].clone());
                }
            }
        }
        index += 1;
    }

    if options.json {
        options.quiet = true;
    }
    let mut session = Session::new(options);

    let Some(command) = command else {
        let _ = session.require_flake();
        session.banner();
        session.heading("GETTING STARTED");
        session.note("Run `kuro menu` for the interactive Command Center.");
        session.note("Run `kuro help` for the full command reference.");
        session.blank();
        session.heading("COMMON OPERATIONS");
        let mut table = style::Table::new(&["COMMAND", "DESCRIPTION"]);
        table.row(&["sync", "Apply system and Home Manager configuration"]);
        table.row(&["status", "Inspect the current system state"]);
        table.row(&["generations", "Browse available generations"]);
        table.row(&["update", "Refresh flake inputs"]);
        session.print_table(&table);
        return;
    };

    if command == "help" || command == "h" {
        print_help(&session.options);
        return;
    }

    if command == "menu" {
        match menu::show(&session) {
            Ok(Some((name, args))) => {
                let args: Vec<OsString> = args.into_iter().map(OsString::from).collect();
                dispatch(&mut session, &name, &args);
            }
            Ok(None) => {}
            Err(error) => {
                eprintln!("  {}  {}", session.theme.error("✗"), error);
                std::process::exit(1);
            }
        }
        return;
    }

    dispatch(&mut session, &command, &rest);
}

fn dispatch(session: &mut Session, command: &str, args: &[OsString]) {
    match commands::run(session, command, args) {
        Ok(()) => {}
        Err(message) => {
            if !message.is_empty() {
                eprintln!("  {}  {}", session.theme.error("✗"), message);
            }
            std::process::exit(1);
        }
    }
}

fn fail_plain(message: &str) -> ! {
    eprintln!("kuro: {message}");
    std::process::exit(2);
}

fn print_help(options: &Options) {
    let session = Session::new(options.clone());
    for (index, line) in HELP.lines().enumerate() {
        if index == 0 {
            println!("{}", session.theme.primary_bold(line));
            continue;
        }
        if line.trim().is_empty() {
            println!();
            continue;
        }
        if !line.starts_with(' ') && line.ends_with(':') {
            println!("{}", session.theme.heading(line));
            continue;
        }
        if line.starts_with("  -") || line.starts_with("      --") {
            println!("{}", session.theme.muted(line));
            continue;
        }
        if line.starts_with("  ") {
            let trimmed = line.trim_start();
            let split = trimmed
                .find("  ")
                .or_else(|| trimmed.find(char::is_whitespace))
                .unwrap_or(trimmed.len());
            let (left, right) = trimmed.split_at(split);
            println!(
                "  {}{}",
                session.theme.primary(&format!("{left:<28}")),
                session.theme.muted(right.trim_start())
            );
            continue;
        }
        println!("{}", session.theme.muted(line));
    }
}
