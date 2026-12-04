//! Before/after showcase of rrsreadline.
//!
//! Runs every scenario of `showcase/scenarios.rs` with two binaries in a real
//! shell inside a pseudo-terminal (the harness of the integration tests) and
//! writes, to `--out`:
//!
//! - `index.html`: a self-contained page with the screens side by side;
//! - `report.md`: the summary table;
//! - `screens.txt`: every captured screen as plain text.
//!
//! ```sh
//! cargo run --release --example showcase -- \
//!     --before ~/.cache/rrsreadline-try/v0.1.6/Darwin-arm64/rrsreadline \
//!     --after target/release/rrsreadline --out target/showcase
//! ```
//!
//! `scripts/showcase.sh` obtains both binaries and runs this for you.

#[cfg(unix)]
#[path = "../tests/common/mod.rs"]
mod common;
#[cfg(unix)]
#[path = "showcase/engine.rs"]
mod engine;
#[cfg(unix)]
#[path = "showcase/model.rs"]
mod model;
#[cfg(unix)]
#[path = "showcase/report.rs"]
mod report;
#[cfg(unix)]
#[path = "showcase/scenarios.rs"]
mod scenarios;

#[cfg(not(unix))]
fn main() {
    eprintln!("showcase: only Unix-like systems are supported");
    std::process::exit(1);
}

#[cfg(unix)]
fn main() {
    std::process::exit(app::run());
}

#[cfg(unix)]
mod app {
    use crate::engine::{self, Programs, Side};
    use crate::report::{self, Labels, Outcome};
    use crate::scenarios;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    const USAGE: &str = "\
Usage: showcase --before BIN --after BIN [--out DIR] [--before-label TEXT]
                [--after-label TEXT] [--only ID[,ID...]] [--strict] [--list]

Environment: RRSREADLINE_SHOWCASE_BASH selects the Bash (4.4+) and
RRSREADLINE_SHOWCASE_FISH the fish (4.0+) to use.";

    struct Args {
        before: PathBuf,
        after: PathBuf,
        out: PathBuf,
        before_label: Option<String>,
        after_label: Option<String>,
        only: Vec<String>,
        strict: bool,
        list: bool,
    }

    fn parse_args() -> Result<Args, String> {
        let mut before = None;
        let mut after = None;
        let mut out = PathBuf::from("target/showcase");
        let mut before_label = None;
        let mut after_label = None;
        let mut only = Vec::new();
        let mut strict = false;
        let mut list = false;
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            let mut value = |name: &str| args.next().ok_or(format!("{name} requires a value"));
            match arg.as_str() {
                "--before" => before = Some(PathBuf::from(value("--before")?)),
                "--after" => after = Some(PathBuf::from(value("--after")?)),
                "--out" => out = PathBuf::from(value("--out")?),
                "--before-label" => before_label = Some(value("--before-label")?),
                "--after-label" => after_label = Some(value("--after-label")?),
                "--only" => only.extend(
                    value("--only")?
                        .split(',')
                        .filter(|id| !id.is_empty())
                        .map(str::to_owned),
                ),
                "--strict" => strict = true,
                "--list" => list = true,
                "-h" | "--help" => {
                    println!("{USAGE}");
                    std::process::exit(0);
                }
                other => return Err(format!("unknown argument `{other}`")),
            }
        }
        if list {
            return Ok(Args {
                before: PathBuf::new(),
                after: PathBuf::new(),
                out,
                before_label,
                after_label,
                only,
                strict,
                list,
            });
        }
        Ok(Args {
            before: before.ok_or("--before is required")?,
            after: after.ok_or("--after is required")?,
            out,
            before_label,
            after_label,
            only,
            strict,
            list,
        })
    }

    pub fn run() -> i32 {
        let args = match parse_args() {
            Ok(args) => args,
            Err(message) => {
                eprintln!("showcase: {message}\n{USAGE}");
                return 2;
            }
        };
        let all = scenarios::all();
        if args.list {
            for scenario in &all {
                println!(
                    "{:<20} {:<5} {}",
                    scenario.id,
                    scenario.shell.label(),
                    scenario.title
                );
            }
            return 0;
        }
        if let Some(unknown) = args
            .only
            .iter()
            .find(|id| !all.iter().any(|scenario| scenario.id == id.as_str()))
        {
            eprintln!("showcase: unknown scenario `{unknown}` (see --list)");
            return 2;
        }
        let before = match absolute_binary(&args.before) {
            Ok(path) => path,
            Err(message) => {
                eprintln!("showcase: --before: {message}");
                return 2;
            }
        };
        let after = match absolute_binary(&args.after) {
            Ok(path) => path,
            Err(message) => {
                eprintln!("showcase: --after: {message}");
                return 2;
            }
        };
        let labels = Labels {
            before: args
                .before_label
                .clone()
                .unwrap_or_else(|| version_of(&before)),
            after: args
                .after_label
                .clone()
                .unwrap_or_else(|| version_of(&after)),
        };
        let programs = Programs {
            zsh: find_program("zsh", |_| true),
            bash: find_bash(),
            fish: find_fish(),
        };
        if programs.zsh.is_none() {
            eprintln!("showcase: zsh was not found; Zsh scenarios are skipped");
        }
        if programs.bash.is_none() {
            eprintln!("showcase: no Bash 4.4+ found; Bash scenarios are skipped");
        }
        if programs.fish.is_none() {
            eprintln!("showcase: no fish 4.0+ found; Fish scenarios are skipped");
        }

        let selected: Vec<_> = all
            .iter()
            .filter(|scenario| args.only.is_empty() || args.only.iter().any(|id| id == scenario.id))
            .collect();
        let total = selected.len();
        let mut outcomes = Vec::new();
        for (index, scenario) in selected.into_iter().enumerate() {
            eprint!("[{}/{total}] {} ... ", index + 1, scenario.id);
            let started = Instant::now();
            let mut before_captures = engine::run(scenario, &before, Side::Before, &programs);
            let mut after_captures = engine::run(scenario, &after, Side::After, &programs);
            engine::apply_versus(scenario, &mut before_captures, &mut after_captures);
            let verdict = report::verdict(scenario, &before_captures, &after_captures);
            eprintln!(
                "{} {} ({:.1} s)",
                verdict.emoji(),
                verdict.text(),
                started.elapsed().as_secs_f64()
            );
            outcomes.push(Outcome {
                scenario,
                before: before_captures,
                after: after_captures,
                verdict,
            });
        }

        let generated = now_utc();
        if let Err(error) = std::fs::create_dir_all(&args.out) {
            eprintln!("showcase: cannot create {}: {error}", args.out.display());
            return 1;
        }
        let files = [
            ("index.html", report::html(&outcomes, &labels, &generated)),
            (
                "report.md",
                report::markdown(&outcomes, &labels, &generated),
            ),
            ("screens.txt", report::screens(&outcomes, &labels)),
        ];
        for (name, contents) in files {
            let path = args.out.join(name);
            if let Err(error) = std::fs::write(&path, contents) {
                eprintln!("showcase: cannot write {}: {error}", path.display());
                return 1;
            }
        }
        let index = args.out.join("index.html");
        let index = index.canonicalize().unwrap_or(index);
        let succeeded = outcomes
            .iter()
            .filter(|outcome| outcome.verdict.is_success())
            .count();
        eprintln!(
            "showcase: {succeeded}/{} scenarios show their improvement",
            outcomes.len()
        );
        println!("{}", index.display());
        if args.strict && succeeded != outcomes.len() {
            1
        } else {
            0
        }
    }

    fn absolute_binary(path: &Path) -> Result<PathBuf, String> {
        let path = path
            .canonicalize()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if !is_executable(&path) {
            return Err(format!("{} is not executable", path.display()));
        }
        Ok(path)
    }

    fn version_of(binary: &Path) -> String {
        engine::run_with_timeout(
            Command::new(binary).arg("--version"),
            Duration::from_secs(5),
        )
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| binary.display().to_string())
    }

    fn is_executable(path: &Path) -> bool {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    }

    fn find_program(name: &str, accept: impl Fn(&Path) -> bool) -> Option<PathBuf> {
        let search = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&search)
            .map(|dir| dir.join(name))
            .find(|candidate| is_executable(candidate) && accept(candidate))
    }

    fn bash_is_recent(bash: &Path) -> bool {
        engine::run_with_timeout(
            Command::new(bash).args([
                "-c",
                "(( BASH_VERSINFO[0] > 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] >= 4) ))",
            ]),
            Duration::from_secs(5),
        )
        .is_some_and(|output| output.code == Some(0))
    }

    /// `RRSREADLINE_SHOWCASE_BASH`, then the first Bash 4.4+ on `PATH`, then
    /// the usual Homebrew locations (macOS ships Bash 3.2).
    fn find_bash() -> Option<PathBuf> {
        if let Some(bash) = std::env::var_os("RRSREADLINE_SHOWCASE_BASH") {
            let bash = PathBuf::from(bash);
            return bash_is_recent(&bash).then_some(bash);
        }
        find_program("bash", bash_is_recent).or_else(|| {
            ["/opt/homebrew/bin/bash", "/usr/local/bin/bash"]
                .into_iter()
                .map(PathBuf::from)
                .find(|bash| is_executable(bash) && bash_is_recent(bash))
        })
    }

    /// Whether `fish --version` (`fish, version 4.9.3`) is 4.0 or newer,
    /// which the Fish adapter requires.
    fn fish_is_recent(fish: &Path) -> bool {
        engine::run_with_timeout(Command::new(fish).arg("--version"), Duration::from_secs(5))
            .and_then(|output| String::from_utf8(output.stdout).ok())
            .and_then(|text| {
                let version = text.trim().rsplit(' ').next()?.to_owned();
                version.split('.').next()?.parse::<u32>().ok()
            })
            .is_some_and(|major| major >= 4)
    }

    /// `RRSREADLINE_SHOWCASE_FISH`, then the first fish 4.0+ on `PATH`, then
    /// the usual Homebrew locations.
    fn find_fish() -> Option<PathBuf> {
        if let Some(fish) = std::env::var_os("RRSREADLINE_SHOWCASE_FISH") {
            let fish = PathBuf::from(fish);
            return fish_is_recent(&fish).then_some(fish);
        }
        find_program("fish", fish_is_recent).or_else(|| {
            ["/opt/homebrew/bin/fish", "/usr/local/bin/fish"]
                .into_iter()
                .map(PathBuf::from)
                .find(|fish| is_executable(fish) && fish_is_recent(fish))
        })
    }

    /// The current UTC time as `YYYY-MM-DD HH:MM UTC`.
    fn now_utc() -> String {
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_secs());
        let days = i64::try_from(seconds / 86_400).unwrap_or(0);
        let rest = seconds % 86_400;
        // Howard Hinnant's civil-from-days algorithm.
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        format!(
            "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
            rest / 3600,
            rest % 3600 / 60
        )
    }
}
