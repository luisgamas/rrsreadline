//! Runs scenarios against one binary and captures a screen per step.
//!
//! Shell scenarios use the pseudo-terminal harness of the integration tests
//! (`tests/common/mod.rs`). Nothing here panics on an unexpected screen: a
//! step that never reaches its condition is captured as it is and marked as
//! timed out, so an old binary that behaves differently cannot hang the run.

use crate::common::{DEFAULT_LOCALE, ShellOptions, ShellSession, shell_single_quote};
use crate::model::{Action, Cell, Color, Ready, Scenario, Screen, Shell, Step};
use std::num::NonZeroU16;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long the shell must stay silent before a screen is captured.
const QUIET: Duration = Duration::from_millis(350);
/// The "before" binary often never reaches a step's condition; do not wait
/// the full step timeout for it.
const BEFORE_TIMEOUT: Duration = Duration::from_secs(3);
const SETUP_TIMEOUT: Duration = Duration::from_secs(20);
/// Printed at the end of the setup; it also clears the screen.
const CLEAR: &str = "\x1b[H\x1b[2J\x1b[3J";

/// Which side of the comparison a run is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Before,
    After,
}

/// The programs a run needs.
pub struct Programs {
    pub zsh: Option<PathBuf>,
    pub bash: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub enum Status {
    /// The step finished normally.
    Ok,
    /// Nothing was written to the terminal after the keys were sent.
    NoResponse,
    /// The step's condition was not reached in time.
    TimedOut(String),
    /// The scenario could not run (missing shell, setup failure, ...).
    Failed(String),
    /// The feature does not exist in this binary.
    Unavailable,
}

#[derive(Clone, Debug)]
pub struct Capture {
    pub screen: Option<Screen>,
    pub status: Status,
    /// Whether the step's expectation holds on this screen.
    pub expect_met: Option<bool>,
}

impl Capture {
    fn without_screen(status: Status) -> Self {
        Self {
            screen: None,
            status,
            expect_met: None,
        }
    }
}

/// Runs `scenario` with `binary` and returns one capture per step.
pub fn run(scenario: &Scenario, binary: &Path, side: Side, programs: &Programs) -> Vec<Capture> {
    let fail_all = |status: Status| {
        scenario
            .steps
            .iter()
            .map(|_| Capture::without_screen(status.clone()))
            .collect()
    };
    if side == Side::Before && scenario.after_only {
        return fail_all(Status::Unavailable);
    }
    let shell_program = match scenario.shell {
        Shell::Zsh => programs.zsh.as_deref(),
        Shell::Bash => programs.bash.as_deref(),
        Shell::Cli => return run_cli(scenario, binary),
    };
    let Some(shell_program) = shell_program else {
        return fail_all(Status::Failed(missing_shell(scenario.shell)));
    };
    match catch_unwind(AssertUnwindSafe(|| {
        run_pty(scenario, binary, side, shell_program)
    })) {
        Ok(captures) => captures,
        Err(panic) => {
            let message = panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_owned()))
                .unwrap_or_else(|| "error inesperado".to_owned());
            fail_all(Status::Failed(message))
        }
    }
}

pub fn missing_shell(shell: Shell) -> String {
    match shell {
        Shell::Zsh => "zsh no está instalado".to_owned(),
        Shell::Bash => "se necesita Bash 4.4 o posterior".to_owned(),
        Shell::Cli => String::new(),
    }
}

fn run_pty(scenario: &Scenario, binary: &Path, side: Side, shell_program: &Path) -> Vec<Capture> {
    let program = shell_program.to_string_lossy().into_owned();
    let argv = match scenario.shell {
        Shell::Zsh => vec![program, "-f".to_owned()],
        _ => vec![
            program,
            "--norc".to_owned(),
            "--noprofile".to_owned(),
            "-i".to_owned(),
        ],
    };
    let mut options = ShellOptions::new(argv).window_size(scenario.rows, scenario.cols);
    if let Some(config) = scenario.config {
        options = options.config(config);
    }
    for (key, value) in &scenario.env {
        options = options.env(*key, *value);
    }
    let mut session = options.spawn();
    let history = session.home().join(scenario.shell.history_file());
    if let Err(error) = std::fs::write(&history, &scenario.history) {
        let status = Status::Failed(format!("no se pudo escribir el historial: {error}"));
        return scenario
            .steps
            .iter()
            .map(|_| Capture::without_screen(status.clone()))
            .collect();
    }

    let binary = shell_single_quote(&binary.to_string_lossy());
    let (prompt, init) = match scenario.shell {
        Shell::Zsh => ("PROMPT='demo%% '", "zsh"),
        _ => ("PS1='demo\\$ '", "bash"),
    };
    let setup = format!(
        "{prelude}{prompt}\neval \"$({binary} init {init})\"\n\
         {epilogue}printf '\\033[H\\033[2J\\033[3J'\n",
        prelude = with_newline(scenario.prelude),
        epilogue = with_newline(scenario.epilogue),
    );
    session.send(setup.as_bytes());
    let deadline = Instant::now() + SETUP_TIMEOUT;
    while !session.output().contains(CLEAR) {
        if Instant::now() >= deadline {
            let screen = capture(&session, scenario);
            let mut captures = vec![Capture {
                screen: Some(screen),
                status: Status::Failed("la integración no terminó de cargarse".to_owned()),
                expect_met: None,
            }];
            captures.extend(
                scenario
                    .steps
                    .iter()
                    .skip(1)
                    .map(|_| Capture::without_screen(Status::Failed("sin ejecutar".to_owned()))),
            );
            return captures;
        }
        session.drain(Duration::from_millis(50));
    }
    session.drain(QUIET);

    scenario
        .steps
        .iter()
        .map(|step| run_step(&mut session, scenario, step, side))
        .collect()
}

fn with_newline(code: &str) -> String {
    if code.is_empty() || code.ends_with('\n') {
        code.to_owned()
    } else {
        format!("{code}\n")
    }
}

fn run_step(session: &mut ShellSession, scenario: &Scenario, step: &Step, side: Side) -> Capture {
    let Action::Keys(keys) = &step.action else {
        return Capture::without_screen(Status::Failed(
            "un paso de CLI en un escenario de shell".to_owned(),
        ));
    };
    let timeout = match side {
        Side::Before => step.timeout.min(BEFORE_TIMEOUT),
        Side::After => step.timeout,
    };
    let before = session.output().len();
    session.send(keys);
    let mut status = Status::Ok;
    match &step.ready {
        Ready::Settle => {
            let deadline = Instant::now() + timeout;
            while session.output().len() == before && Instant::now() < deadline {
                session.drain(Duration::from_millis(50));
            }
        }
        Ready::Screen(description, predicate) => {
            let deadline = Instant::now() + timeout;
            loop {
                if predicate(&live_screen(session, scenario)) {
                    break;
                }
                if Instant::now() >= deadline {
                    status = Status::TimedOut(description.clone());
                    break;
                }
                let start = Instant::now();
                session.drain(Duration::from_millis(50));
                if start.elapsed() < Duration::from_millis(20) {
                    // The shell exited; avoid spinning until the deadline.
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
        Ready::Pause(duration) => {
            let deadline = Instant::now() + *duration;
            while Instant::now() < deadline {
                session.drain(Duration::from_millis(50));
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
    session.drain(QUIET);
    if session.output().len() == before {
        status = Status::NoResponse;
    }
    let screen = capture(session, scenario);
    let expect_met = step.expect.as_ref().map(|check| (check.predicate)(&screen));
    Capture {
        screen: Some(screen),
        status,
        expect_met,
    }
}

/// The screen as tracked by the harness, without cell attributes; cheap
/// enough to poll.
fn live_screen(session: &ShellSession, scenario: &Scenario) -> Screen {
    Screen {
        rows: session.screen(),
        cells: Vec::new(),
        cursor: Some(session.cursor()),
        prompt: scenario.shell.prompt(),
    }
}

/// Renders everything the shell printed since it started with `vt100`,
/// keeping colors and attributes.
fn capture(session: &ShellSession, scenario: &Scenario) -> Screen {
    let rows = NonZeroU16::new(scenario.rows).unwrap_or(NonZeroU16::MIN);
    let cols = NonZeroU16::new(scenario.cols).unwrap_or(NonZeroU16::MIN);
    let mut parser = vt100::Parser::new(rows, cols, 0);
    parser.process(session.output().as_bytes());
    let screen = parser.screen();
    let text_rows = screen
        .rows(0, cols.get())
        .map(|row| row.trim_end().to_owned())
        .collect();
    let cells = (0..rows.get())
        .map(|row| {
            (0..cols.get())
                .map(|col| {
                    screen
                        .cell(row, col)
                        .map_or_else(Cell::default, |cell| Cell {
                            text: cell.contents().to_owned(),
                            fg: color(cell.fgcolor()),
                            bg: color(cell.bgcolor()),
                            bold: cell.bold(),
                            dim: cell.dim(),
                            italic: cell.italic(),
                            underline: cell.underline(),
                            inverse: cell.inverse(),
                            continuation: cell.is_wide_continuation(),
                        })
                })
                .collect()
        })
        .collect();
    Screen {
        rows: text_rows,
        cells,
        cursor: (!screen.hide_cursor()).then(|| screen.cursor_position()),
        prompt: scenario.shell.prompt(),
    }
}

fn color(color: vt100::Color) -> Color {
    match color {
        vt100::Color::Default => Color::Default,
        vt100::Color::Idx(index) => Color::Idx(index),
        vt100::Color::Rgb(red, green, blue) => Color::Rgb(red, green, blue),
    }
}

fn run_cli(scenario: &Scenario, binary: &Path) -> Vec<Capture> {
    let home = std::env::temp_dir().join(format!(
        "rrsreadline-showcase-{}-{}",
        std::process::id(),
        scenario.id
    ));
    let _ = std::fs::remove_dir_all(&home);
    let prepared = std::fs::create_dir_all(home.join(".config/rrsreadline"))
        .and_then(|()| std::fs::write(home.join(Shell::Cli.history_file()), &scenario.history))
        .and_then(|()| match scenario.config {
            Some(config) => std::fs::write(home.join(".config/rrsreadline/config.toml"), config),
            None => Ok(()),
        });
    let captures = match prepared {
        Ok(()) => scenario
            .steps
            .iter()
            .map(|step| run_cli_step(scenario, step, binary, &home))
            .collect(),
        Err(error) => scenario
            .steps
            .iter()
            .map(|_| Capture::without_screen(Status::Failed(error.to_string())))
            .collect(),
    };
    let _ = std::fs::remove_dir_all(&home);
    captures
}

fn run_cli_step(scenario: &Scenario, step: &Step, binary: &Path, home: &Path) -> Capture {
    let Action::Run(args) = &step.action else {
        return Capture::without_screen(Status::Failed(
            "un paso de teclado en un escenario de CLI".to_owned(),
        ));
    };
    let mut command = Command::new(binary);
    command
        .args(args)
        .current_dir(home)
        .env("HOME", home)
        .env("LANG", DEFAULT_LOCALE)
        .env("SHELL", "/bin/zsh")
        .env_remove("HISTFILE")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("LC_ALL")
        .env_remove("LC_CTYPE");
    for (key, value) in &scenario.env {
        command.env(key, value);
    }
    let Some(output) = run_with_timeout(&mut command, step.timeout) else {
        return Capture::without_screen(Status::TimedOut(
            "que el comando termine o se pueda ejecutar".to_owned(),
        ));
    };

    // Paths inside the temporary HOME are shown relative to `~`.
    let home_text = home.to_string_lossy().into_owned();
    let clean = |bytes: &[u8]| String::from_utf8_lossy(bytes).replace(&home_text, "~");
    let mut lines: Vec<(String, Color, bool)> = vec![(
        format!("$ rrsreadline {}", args.join(" ")),
        Color::Idx(4),
        true,
    )];
    lines.extend(
        clean(&output.stdout)
            .lines()
            .map(|line| (line.to_owned(), Color::Default, false)),
    );
    lines.extend(
        clean(&output.stderr)
            .lines()
            .map(|line| (line.to_owned(), Color::Idx(1), false)),
    );
    let code = output
        .code
        .map_or_else(|| "señal".to_owned(), |code| code.to_string());
    lines.push((format!("(código de salida: {code})"), Color::Idx(8), false));

    let screen = Screen {
        rows: lines.iter().map(|(text, _, _)| text.clone()).collect(),
        cells: lines
            .iter()
            .map(|(text, fg, bold)| {
                text.chars()
                    .map(|character| Cell {
                        text: character.to_string(),
                        fg: *fg,
                        bold: *bold,
                        ..Cell::default()
                    })
                    .collect()
            })
            .collect(),
        cursor: None,
        prompt: Shell::Cli.prompt(),
    };
    let expect_met = step.expect.as_ref().map(|check| (check.predicate)(&screen));
    Capture {
        screen: Some(screen),
        status: Status::Ok,
        expect_met,
    }
}

/// What a command printed, and how it ended.
pub struct Finished {
    /// `None` when it was killed by a signal.
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Runs `command` with piped output, killing it after `timeout`. Returns
/// `None` when it did not finish in time. The pipes are read on threads, so
/// a background process that keeps them open cannot block the caller.
pub fn run_with_timeout(command: &mut Command, timeout: Duration) -> Option<Finished> {
    use std::io::Read;
    use std::sync::mpsc;

    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let (sender, receiver) = mpsc::channel();
    for (index, pipe) in [
        child
            .stdout
            .take()
            .map(|pipe| Box::new(pipe) as Box<dyn Read + Send>),
        child
            .stderr
            .take()
            .map(|pipe| Box::new(pipe) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .enumerate()
    {
        let sender = sender.clone();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            let _ = sender.send((index, bytes));
        });
    }
    drop(sender);

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    }?;
    let mut outputs = [Vec::new(), Vec::new()];
    let collect_until = Instant::now() + Duration::from_secs(1);
    for _ in 0..2 {
        let remaining = collect_until.saturating_duration_since(Instant::now());
        match receiver.recv_timeout(remaining) {
            Ok((index, bytes)) => outputs[index] = bytes,
            Err(_) => break,
        }
    }
    let [stdout, stderr] = outputs;
    Some(Finished {
        code: status.code(),
        stdout,
        stderr,
    })
}
