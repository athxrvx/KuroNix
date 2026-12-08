// Child process execution with live line events. Kept independent of the UI so
// the commands can decide how much detail to show.

use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;

pub struct Spec {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
    pub stdin_null: bool,
    /// Do not surface stdout lines as activity; still collect them.
    pub quiet_stdout: bool,
}

impl Spec {
    pub fn new(program: impl Into<OsString>, args: Vec<OsString>) -> Self {
        Self {
            program: program.into(),
            args,
            env: Vec::new(),
            stdin_null: false,
            quiet_stdout: false,
        }
    }

    pub fn env(mut self, key: &str, value: &str) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    pub fn quiet_stdout(mut self) -> Self {
        self.quiet_stdout = true;
        self
    }

    pub fn null_stdin(mut self) -> Self {
        self.stdin_null = true;
        self
    }

    pub fn display(&self) -> String {
        let mut parts = vec![shell_quote(&self.program.to_string_lossy())];
        for arg in &self.args {
            parts.push(shell_quote(&arg.to_string_lossy()));
        }
        parts.join(" ")
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.args);
        for (key, value) in &self.env {
            command.env(key, value);
        }
        if self.stdin_null {
            command.stdin(Stdio::null());
        }
        command
    }
}

pub enum Event {
    Line { text: String, stderr: bool },
    Exit { code: i32 },
}

pub struct Outcome {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Outcome {
    pub fn success(&self) -> bool {
        self.code == 0
    }
}

/// Stream both streams as lines while collecting them. Returns the collected
/// output once the child exits.
pub fn run(spec: &Spec, handler: &mut dyn FnMut(Event)) -> Result<Outcome, String> {
    let mut child = spec
        .command()
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not run {}: {error}", spec.program.to_string_lossy()))?;

    let (tx, rx) = mpsc::channel::<(bool, String)>();
    let mut readers = Vec::new();

    if let Some(stream) = child.stdout.take() {
        let tx = tx.clone();
        readers.push(thread::spawn(move || {
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if tx.send((true, line.trim_end().to_string())).is_err() {
                            break;
                        }
                    }
                }
            }
        }));
    }
    if let Some(stream) = child.stderr.take() {
        let tx = tx.clone();
        readers.push(thread::spawn(move || {
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if tx.send((false, line.trim_end().to_string())).is_err() {
                            break;
                        }
                    }
                }
            }
        }));
    }
    drop(tx);

    let mut stdout = String::new();
    let mut stderr = String::new();
    for (is_stdout, text) in rx {
        if is_stdout {
            stdout.push_str(&text);
            stdout.push('\n');
            if !spec.quiet_stdout {
                handler(Event::Line { text, stderr: false });
            }
        } else {
            stderr.push_str(&text);
            stderr.push('\n');
            handler(Event::Line { text, stderr: true });
        }
    }
    for reader in readers {
        let _ = reader.join();
    }

    let status = child
        .wait()
        .map_err(|error| format!("could not wait for {}: {error}", spec.program.to_string_lossy()))?;
    let code = status.code().unwrap_or(1);
    handler(Event::Exit { code });
    Ok(Outcome { code, stdout, stderr })
}

/// Run a command with inherited stdio, handing the terminal to it.
pub fn handoff(program: &OsStr, args: &[OsString]) -> Result<i32, String> {
    let status = Command::new(program)
        .args(args)
        .status()
        .map_err(|error| format!("could not run {}: {error}", program.to_string_lossy()))?;
    Ok(status.code().unwrap_or(1))
}

/// One-shot capture used for inspection commands.
pub fn capture(program: &str, args: &[&str]) -> Option<Outcome> {
    let output: Output = Command::new(program).args(args).output().ok()?;
    Some(Outcome {
        code: output.status.code().unwrap_or(1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

pub fn capture_spec(spec: &Spec) -> Option<Outcome> {
    let output = spec.command().output().ok()?;
    Some(Outcome {
        code: output.status.code().unwrap_or(1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

pub fn find_executable(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for directory in std::env::split_paths(&path) {
        let candidate = directory.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn shell_quote(text: &str) -> String {
    if !text.is_empty()
        && text
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "/._-:=+@%^,".contains(ch))
    {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

pub fn print_args(spec: &Spec) {
    println!("  {} {}", "\x1b[2m$\x1b[0m", spec.display());
    let _ = std::io::stdout().flush();
}
