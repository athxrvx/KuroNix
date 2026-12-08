// Terminal styling. Everything Kuro prints goes through this module so the
// whole CLI shares one visual language.

use std::io::IsTerminal;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ColourSupport {
    None,
    Ansi256,
    True,
}

#[derive(Clone, Copy)]
pub struct Colour {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub ansi: u8,
}

const PRIMARY: Colour = Colour { r: 0x89, g: 0xb4, b: 0xfa, ansi: 117 };
const ACCENT: Colour = Colour { r: 0xcb, g: 0xa6, b: 0xf7, ansi: 183 };
const TEXT: Colour = Colour { r: 0xcd, g: 0xd6, b: 0xf4, ansi: 189 };
const MUTED: Colour = Colour { r: 0xa6, g: 0xad, b: 0xc8, ansi: 145 };
const FAINT: Colour = Colour { r: 0x6c, g: 0x70, b: 0x86, ansi: 242 };
const OK: Colour = Colour { r: 0xa6, g: 0xe3, b: 0xa1, ansi: 114 };
const WARN: Colour = Colour { r: 0xf9, g: 0xe2, b: 0xaf, ansi: 222 };
const ERROR: Colour = Colour { r: 0xf3, g: 0x8b, b: 0xa8, ansi: 211 };

#[derive(Clone, Copy)]
pub struct Theme {
    pub support: ColourSupport,
}

impl Theme {
    pub fn detect(no_color: bool) -> Self {
        let support = if no_color
            || std::env::var_os("NO_COLOR").is_some()
            || std::env::var("TERM").map(|term| term == "dumb").unwrap_or(false)
            || !std::io::stdout().is_terminal()
        {
            ColourSupport::None
        } else {
            match std::env::var("COLORTERM") {
                Ok(value) if value.contains("truecolor") || value.contains("24bit") => {
                    ColourSupport::True
                }
                _ => ColourSupport::Ansi256,
            }
        };
        Self { support }
    }

    pub fn colour(&self) -> bool {
        self.support != ColourSupport::None
    }

    fn paint(&self, colour: Colour, bold: bool, text: &str) -> String {
        match self.support {
            ColourSupport::None => text.to_string(),
            ColourSupport::Ansi256 => {
                if bold {
                    format!("\x1b[1;38;5;{}m{text}\x1b[0m", colour.ansi)
                } else {
                    format!("\x1b[38;5;{}m{text}\x1b[0m", colour.ansi)
                }
            }
            ColourSupport::True => {
                if bold {
                    format!("\x1b[1;38;2;{};{};{}m{text}\x1b[0m", colour.r, colour.g, colour.b)
                } else {
                    format!("\x1b[38;2;{};{};{}m{text}\x1b[0m", colour.r, colour.g, colour.b)
                }
            }
        }
    }

    pub fn primary(&self, text: &str) -> String {
        self.paint(PRIMARY, false, text)
    }
    pub fn primary_bold(&self, text: &str) -> String {
        self.paint(PRIMARY, true, text)
    }
    pub fn accent(&self, text: &str) -> String {
        self.paint(ACCENT, false, text)
    }
    pub fn text(&self, text: &str) -> String {
        self.paint(TEXT, false, text)
    }
    pub fn bold(&self, text: &str) -> String {
        self.paint(TEXT, true, text)
    }
    pub fn muted(&self, text: &str) -> String {
        self.paint(MUTED, false, text)
    }
    pub fn faint(&self, text: &str) -> String {
        self.paint(FAINT, false, text)
    }
    pub fn ok(&self, text: &str) -> String {
        self.paint(OK, false, text)
    }
    pub fn warn(&self, text: &str) -> String {
        self.paint(WARN, false, text)
    }
    pub fn error(&self, text: &str) -> String {
        self.paint(ERROR, true, text)
    }
    pub fn heading(&self, text: &str) -> String {
        self.paint(ACCENT, true, &text.to_uppercase())
    }
    pub fn meta_label(&self, text: &str) -> String {
        self.paint(FAINT, false, text)
    }
}

/// Width of a string on screen, ignoring ANSI escape sequences.
pub fn visible_width(text: &str) -> usize {
    let mut width = 0usize;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if next.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        width += 1;
    }
    width
}

pub fn truncate(text: &str, max: usize) -> String {
    if visible_width(text) <= max {
        return text.to_string();
    }
    let mut out = String::new();
    let mut used = 0usize;
    for ch in text.chars() {
        if used + 2 >= max {
            break;
        }
        out.push(ch);
        used += 1;
    }
    out.push('…');
    out
}

/// Usable content width, capped so tables stay readable on wide terminals.
pub fn content_width() -> usize {
    let term = terminal_width();
    term.saturating_sub(2).min(76).max(20)
}

pub fn terminal_width() -> usize {
    if let Ok(value) = std::env::var("COLUMNS") {
        if let Ok(width) = value.trim().parse::<usize>() {
            if width >= 20 {
                return width;
            }
        }
    }
    let mut command = std::process::Command::new("stty");
    command.arg("size");
    match std::fs::File::open("/dev/tty") {
        Ok(tty) => {
            command.stdin(tty);
        }
        Err(_) => {
            command.stdin(std::process::Stdio::inherit());
        }
    }
    if let Ok(output) = command.output() {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout);
            if let Some(columns) = text.split_whitespace().nth(1) {
                if let Ok(width) = columns.parse::<usize>() {
                    if width >= 20 {
                        return width;
                    }
                }
            }
        }
    }
    80
}

/// Rules deliberately stop short of the terminal edge so the layout does
/// not feel boxed in.
pub fn rule_width() -> usize {
    (content_width() * 3 / 5).clamp(24, 48)
}

pub fn rule(theme: &Theme, heavy: bool) -> String {
    let width = rule_width();
    let glyph = if heavy { '━' } else { '─' };
    let line: String = std::iter::repeat(glyph).take(width).collect();
    if heavy {
        theme.primary(&line)
    } else {
        theme.faint(&line)
    }
}

pub fn symbol(state: &str, theme: &Theme) -> String {
    match state {
        "complete" => theme.ok("✓"),
        "failed" => theme.error("✗"),
        "running" => theme.primary("›"),
        "waiting" => theme.faint("·"),
        "skipped" => theme.faint("-"),
        "cancelled" => theme.warn("!"),
        "warn" => theme.warn("!"),
        "planned" => theme.faint("○"),
        _ => theme.faint("·"),
    }
}

const SPINNER: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub fn spinner(frame: usize) -> &'static str {
    SPINNER[frame % SPINNER.len()]
}

pub fn state_label(state: &str, theme: &Theme) -> String {
    let text = state.to_uppercase();
    match state {
        "complete" => theme.ok(&text),
        "failed" => theme.error(&text),
        "running" => theme.primary_bold(&text),
        "waiting" => theme.faint(&text),
        "skipped" => theme.faint(&text),
        "cancelled" => theme.warn(&text),
        _ => theme.muted(&text),
    }
}

/// `  [1/6] Evaluating configuration          COMPLETE`
pub fn step_line(theme: &Theme, index: usize, total: usize, name: &str, state: &str) -> String {
    step_line_live(theme, index, total, name, state, None, 0)
}

/// Same line, with a rotating spinner for the active phase and an optional
/// elapsed-time annotation. Timings come from real phase clocks only.
pub fn step_line_live(
    theme: &Theme,
    index: usize,
    total: usize,
    name: &str,
    state: &str,
    elapsed: Option<u64>,
    frame: usize,
) -> String {
    let marker = if state == "running" {
        format!("{} ", theme.primary(spinner(frame)))
    } else {
        String::new()
    };
    let left = format!("  [{index}/{total}] {marker}{name}");
    let mut label = state_label(state, theme);
    if let Some(seconds) = elapsed {
        if seconds > 0 {
            label.push_str(&format!(
                "  {}",
                theme.faint(&crate::time::format_duration(seconds))
            ));
        }
    }
    let pad = content_width()
        .saturating_sub(visible_width(&left) + visible_width(&label))
        .max(1);
    format!("{left}{}{label}", " ".repeat(pad))
}

/// `  HOST       athena`
pub fn meta_line(theme: &Theme, label: &str, value: &str) -> String {
    format!("  {}  {}", theme.meta_label(&format!("{label:<18}")), value)
}

/// `  HOST       athena           PROFILE   NixOS`
pub fn meta_pair(theme: &Theme, left: (&str, &str), right: (&str, &str)) -> String {
    let column = 36usize;
    let first = format!(
        "  {}  {}",
        theme.meta_label(&format!("{:<18}", left.0)),
        left.1
    );
    let pad = column.saturating_sub(visible_width(&first)).max(2);
    format!(
        "{first}{}{}  {}",
        " ".repeat(pad),
        theme.meta_label(&format!("{:<10}", right.0)),
        right.1
    )
}

pub struct Table {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub align_right: Vec<bool>,
}

impl Table {
    pub fn new(headers: &[&str]) -> Self {
        Self {
            headers: headers.iter().map(|value| value.to_string()).collect(),
            rows: Vec::new(),
            align_right: vec![false; headers.len()],
        }
    }

    pub fn right(mut self, columns: &[usize]) -> Self {
        for column in columns {
            if let Some(slot) = self.align_right.get_mut(*column) {
                *slot = true;
            }
        }
        self
    }

    pub fn row(&mut self, cells: &[&str]) {
        self.rows
            .push(cells.iter().map(|value| value.to_string()).collect());
    }

    pub fn render(&self, theme: &Theme) -> Vec<String> {
        if self.rows.is_empty() {
            return Vec::new();
        }
        let mut widths: Vec<usize> = self
            .headers
            .iter()
            .map(|header| visible_width(header))
            .collect();
        for row in &self.rows {
            for (index, cell) in row.iter().enumerate() {
                if let Some(width) = widths.get_mut(index) {
                    *width = (*width).max(visible_width(cell));
                }
            }
        }
        let mut lines = Vec::new();
        let mut header = String::from("  ");
        for (index, cell) in self.headers.iter().enumerate() {
            let padded = pad_cell(cell, widths[index], self.align_right[index]);
            header.push_str(&theme.meta_label(&padded));
            if index + 1 < self.headers.len() {
                header.push_str("  ");
            }
        }
        lines.push(header);
        let divider_width: usize = widths.iter().sum::<usize>() + 2 * (widths.len() - 1);
        lines.push(theme.faint(&format!("  {}", "─".repeat(divider_width))));
        for row in &self.rows {
            let mut line = String::from("  ");
            for (index, cell) in row.iter().enumerate() {
                let padded = pad_cell(cell, widths[index], self.align_right[index]);
                line.push_str(&colorise_cell(&padded, cell, theme));
                if index + 1 < row.len() {
                    line.push_str("  ");
                }
            }
            lines.push(line);
        }
        lines
    }
}

fn pad_cell(cell: &str, width: usize, right: bool) -> String {
    let pad = width.saturating_sub(visible_width(cell));
    if right {
        format!("{}{cell}", " ".repeat(pad))
    } else {
        format!("{cell}{}", " ".repeat(pad))
    }
}

// Tables carry plain values; state words get coloured so the columns still
// line up after styling.
fn colorise_cell(padded: &str, original: &str, theme: &Theme) -> String {
    match original {
        "CURRENT" => theme.ok(padded),
        "PREVIOUS" => theme.primary(padded),
        "AVAILABLE" | "RETAINED" | "PROTECTED" => theme.faint(padded),
        "REMOVE" | "INSTALL" | "ADDED" | "MODIFIED" | "DELETED" | "UPGRADE" => {
            theme.warn(padded)
        }
        "SUCCESS" | "COMPLETE" | "HEALTHY" | "ACTIVE" | "YES" => theme.ok(padded),
        "FAILED" | "NO" => theme.error(padded),
        _ => padded.to_string(),
    }
}

pub fn progress_bar(ratio: f64, width: usize) -> String {
    let ratio = ratio.clamp(0.0, 1.0);
    let filled = (ratio * width as f64).round() as usize;
    format!("[{}{}]", "█".repeat(filled), "░".repeat(width.saturating_sub(filled)))
}

pub fn progress_line(theme: &Theme, label: &str, ratio: f64) -> String {
    let bar = progress_bar(ratio, 20);
    format!(
        "  {:<13}{} {:>3}%",
        label,
        theme.primary(&bar),
        (ratio * 100.0).round() as u32
    )
}

pub fn progress_working(theme: &Theme, label: &str, note: &str) -> String {
    // No known ratio: show an empty track rather than inventing progress.
    let bar = format!("[{}]", "░".repeat(20));
    format!(
        "  {:<13}{} {}",
        label,
        theme.faint(&bar),
        theme.muted(note)
    )
}

