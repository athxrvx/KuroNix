// Interactive Command Center. Uses raw mode through `stty` on /dev/tty, which
// keeps the implementation dependency-free.

use crate::style::{self, Theme};
use crate::ui::Session;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};

struct Entry {
    name: &'static str,
    group: &'static str,
    description: &'static str,
    usage: &'static str,
    example: &'static str,
    confirm: bool,
    needs_args: bool,
}

const ENTRIES: &[Entry] = &[
    Entry { name: "sync", group: "SYSTEM", description: "Synchronise system configuration", usage: "kuro sync [PROFILE]", example: "kuro sync", confirm: true, needs_args: false },
    Entry { name: "switch", group: "SYSTEM", description: "Build and activate system", usage: "kuro switch [PROFILE]", example: "kuro switch", confirm: true, needs_args: false },
    Entry { name: "boot", group: "SYSTEM", description: "Prepare boot generation", usage: "kuro boot [PROFILE]", example: "kuro boot", confirm: true, needs_args: false },
    Entry { name: "test", group: "SYSTEM", description: "Temporary system activation", usage: "kuro test [PROFILE]", example: "kuro test", confirm: true, needs_args: false },
    Entry { name: "build", group: "SYSTEM", description: "Build without activation", usage: "kuro build [PROFILE]", example: "kuro build", confirm: false, needs_args: false },
    Entry { name: "validate", group: "SYSTEM", description: "Validate configuration", usage: "kuro validate", example: "kuro validate", confirm: false, needs_args: false },
    Entry { name: "status", group: "SYSTEM", description: "Inspect system status", usage: "kuro status", example: "kuro status", confirm: false, needs_args: false },
    Entry { name: "generations", group: "GENERATIONS", description: "Browse system generations", usage: "kuro generations [--details ID]", example: "kuro generations", confirm: false, needs_args: false },
    Entry { name: "rollback", group: "GENERATIONS", description: "Restore a generation", usage: "kuro rollback [GENERATION]", example: "kuro rollback", confirm: true, needs_args: false },
    Entry { name: "cleanup", group: "GENERATIONS", description: "Remove old generations", usage: "kuro cleanup [--keep COUNT]", example: "kuro cleanup --keep 5", confirm: true, needs_args: false },
    Entry { name: "update", group: "FLAKE", description: "Update flake inputs", usage: "kuro update [INPUT...]", example: "kuro update", confirm: true, needs_args: false },
    Entry { name: "home", group: "HOME MANAGER", description: "Activate user configuration", usage: "kuro home [PROFILE]", example: "kuro home", confirm: true, needs_args: false },
    Entry { name: "shell", group: "ENVIRONMENTS", description: "Enter development environment", usage: "kuro shell PACKAGE...", example: "kuro shell rustc cargo", confirm: false, needs_args: true },
    Entry { name: "run", group: "ENVIRONMENTS", description: "Execute a package", usage: "kuro run PACKAGE [ARGS...]", example: "kuro run fastfetch", confirm: false, needs_args: true },
    Entry { name: "fhs", group: "ENVIRONMENTS", description: "Enter FHS environment", usage: "kuro fhs [COMMAND...]", example: "kuro fhs", confirm: false, needs_args: false },
    Entry { name: "history", group: "HISTORY", description: "Browse transactions", usage: "kuro history [--details ID]", example: "kuro history", confirm: false, needs_args: false },
    Entry { name: "logs", group: "HISTORY", description: "Inspect transaction logs", usage: "kuro logs [ID] [--phase NAME]", example: "kuro logs", confirm: false, needs_args: false },
];

struct RawMode {
    saved: Option<String>,
    tty: Option<File>,
}

impl RawMode {
    fn enter() -> Option<Self> {
        let output = std::process::Command::new("stty")
            .arg("-g")
            .stdin(File::open("/dev/tty").ok()?)
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let saved = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let status = std::process::Command::new("stty")
            .args(["raw", "-echo"])
            .stdin(File::open("/dev/tty").ok()?)
            .status()
            .ok()?;
        if !status.success() {
            return None;
        }
        let tty = OpenOptions::new().read(true).write(true).open("/dev/tty").ok()?;
        Some(Self {
            saved: Some(saved),
            tty: Some(tty),
        })
    }

    fn restore(&mut self) {
        if let Some(saved) = self.saved.take() {
            if let Ok(tty) = File::open("/dev/tty") {
                let _ = std::process::Command::new("stty")
                    .arg(&saved)
                    .stdin(tty)
                    .status();
            }
        }
        self.tty = None;
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        self.restore();
    }
}

pub fn show(session: &Session) -> Result<Option<(String, Vec<String>)>, String> {
    if !session.is_interactive() || session.options.json {
        return fallback(session);
    }
    let mut raw = match RawMode::enter() {
        Some(raw) => raw,
        None => return fallback(session),
    };
    let theme = &session.theme;
    let mut query = String::new();
    let mut selected = 0usize;
    let mut scroll = 0usize;

    loop {
        let filtered: Vec<&Entry> = ENTRIES
            .iter()
            .filter(|entry| matches(entry, &query))
            .collect();
        if filtered.is_empty() {
            selected = 0;
        } else if selected >= filtered.len() {
            selected = filtered.len() - 1;
        }
        let height = 22usize;
        if selected < scroll {
            scroll = selected;
        }
        if selected >= scroll + height {
            scroll = selected + 1 - height;
        }
        draw(theme, &query, &filtered, selected, scroll, session);
        let mut buffer = [0u8; 16];
        let Some(tty) = raw.tty.as_mut() else {
            return Ok(None);
        };
        let count = tty.read(&mut buffer).map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        let bytes = &buffer[..count];
        if bytes == b"\x1b" {
            break;
        }
        if bytes.starts_with(b"\x1b[A") {
            if selected > 0 {
                selected -= 1;
            }
            continue;
        }
        if bytes.starts_with(b"\x1b[B") {
            if !filtered.is_empty() && selected + 1 < filtered.len() {
                selected += 1;
            }
            continue;
        }
        if bytes.starts_with(b"\x1b") {
            continue;
        }
        match bytes[0] {
            b'\r' | b'\n' => {
                if let Some(entry) = filtered.get(selected) {
                    let mut args: Vec<String> = Vec::new();
                    if entry.needs_args {
                        raw.restore();
                        print!("\n  {} ", theme.bold("Arguments:"));
                        let _ = std::io::stdout().flush();
                        let mut line = String::new();
                        std::io::stdin()
                            .read_line(&mut line)
                            .map_err(|error| error.to_string())?;
                        args = line.split_whitespace().map(str::to_string).collect();
                        if args.is_empty() {
                            return Ok(None);
                        }
                    }
                    let result = (entry.name.to_string(), args);
                    raw.restore();
                    clear_screen();
                    return Ok(Some(result));
                }
            }
            3 => break, // Ctrl+C
            127 | 8 => {
                query.pop();
                selected = 0;
                scroll = 0;
            }
            byte if byte >= 32 => {
                let ch = byte as char;
                query.push(ch);
                selected = 0;
                scroll = 0;
            }
            _ => {}
        }
    }
    raw.restore();
    println!();
    Ok(None)
}

fn matches(entry: &Entry, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let needle = query.to_lowercase();
    entry.name.to_lowercase().contains(&needle)
        || entry.description.to_lowercase().contains(&needle)
        || entry.group.to_lowercase().contains(&needle)
}

fn draw(
    theme: &Theme,
    query: &str,
    entries: &[&Entry],
    selected: usize,
    scroll: usize,
    session: &Session,
) {
    clear_screen();
    println!();
    println!(
        "  {}  {}   {}",
        theme.primary_bold("KURO"),
        theme.muted("Command Center"),
        theme.faint(crate::VERSION)
    );
    println!(
        "  {}  ·  {}",
        theme.bold(&crate::model::hostname()),
        theme.accent(&session.flake_label())
    );
    println!("  {}", style::rule(theme, false));
    println!();
    print!("  {} {}", theme.meta_label("SEARCH"), theme.text(query));
    print!("\x1b[?25h");
    // Keep the cursor on the search line by drawing it last would be complex;
    // the caret is hidden and the query is still visible above the list.
    print!("\x1b[?25l");
    println!();
    println!();

    if entries.is_empty() {
        println!("  {}", theme.muted("No matching commands."));
    }

    let mut last_group = "";
    let mut index = 0usize;
    for entry in entries.iter().skip(scroll).take(24) {
        let position = scroll + index;
        if entry.group != last_group {
            if !last_group.is_empty() {
                println!();
            }
            println!("  {}", theme.heading(entry.group));
            last_group = entry.group;
        }
        let marker = if position == selected {
            theme.primary("›")
        } else {
            theme.faint(" ")
        };
        if position == selected {
            println!(
                "    {marker} {:<14}{}",
                theme.primary_bold(entry.name),
                theme.text(entry.description)
            );
        } else {
            println!(
                "      {:<14}{}",
                theme.text(entry.name),
                theme.faint(entry.description)
            );
        }
        index += 1;
    }

    println!();
    println!("  {}", style::rule(theme, true));
    if let Some(entry) = entries.get(selected) {
        println!(
            "  {} {}",
            theme.primary_bold(entry.name),
            theme.muted(entry.description)
        );
        println!("  {}", style::meta_line(theme, "USAGE", entry.usage));
        println!("  {}", style::meta_line(theme, "EXAMPLE", entry.example));
        println!(
            "  {}",
            style::meta_line(
                theme,
                "SAFETY",
                if entry.confirm {
                    "Confirmation required"
                } else {
                    "Read-only / no activation"
                }
            )
        );
    }
    println!("  {}", style::rule(theme, false));
    println!(
        "  {}",
        theme.faint("↑↓ Navigate   Enter Select   Esc Exit   Type to search")
    );
    let _ = std::io::stdout().flush();
}

fn clear_screen() {
    print!("\x1b[?25l\x1b[2J\x1b[H");
    let _ = std::io::stdout().flush();
}

fn fallback(session: &Session) -> Result<Option<(String, Vec<String>)>, String> {
    println!();
    println!("  {}", session.theme.primary_bold("KURO · Command Center"));
    session.meta("HOST", &crate::model::hostname());
    println!();
    for (index, entry) in ENTRIES.iter().enumerate() {
        println!(
            "  {:>2}. {:<14}{}",
            index + 1,
            entry.name,
            entry.description
        );
    }
    println!();
    print!("  {} ", session.theme.bold("Command number:"));
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|error| error.to_string())?;
    let Ok(number) = line.trim().parse::<usize>() else {
        return Ok(None);
    };
    let Some(entry) = ENTRIES.get(number.saturating_sub(1)) else {
        return Ok(None);
    };
    let mut args: Vec<String> = Vec::new();
    if entry.needs_args {
        print!("  {} ", session.theme.bold("Arguments:"));
        let _ = std::io::stdout().flush();
        let mut arguments = String::new();
        std::io::stdin()
            .read_line(&mut arguments)
            .map_err(|error| error.to_string())?;
        args = arguments.split_whitespace().map(str::to_string).collect();
    }
    Ok(Some((entry.name.to_string(), args)))
}
