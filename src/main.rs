//! kurita: a planned companion to kausa that proposes remediations for the Kubernetes incidents
//! kausa detects.
//!
//! Pre-release. The binary prints its version or a short help, or runs `kurita run`, the loop
//! that proposes Remediations for kausa's Incidents and applies nothing ([`kurita::run`]).

use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;

use kurita::cli::{self, RunConfig};

const VERSION_LINE: &str = concat!(env!("CARGO_PKG_NAME"), " ", env!("CARGO_PKG_VERSION"), "\n");

/// The help before the options of `kurita run` ([`cli::RUN_HELP`]).
const HELP_HEAD: &str = concat!(
    env!("CARGO_PKG_NAME"),
    " ",
    env!("CARGO_PKG_VERSION"),
    "\n",
    env!("CARGO_PKG_DESCRIPTION"),
    ".\n",
    "\n",
    "Status: pre-release. kurita run proposes Remediations for kausa's Incidents\n",
    "and applies nothing; no release has shipped it yet (ADR 0008 was accepted).\n",
    "\n",
    "Usage:\n",
    "  kurita                 Print the version\n",
    "  kurita -V, --version   Print the version\n",
    "  kurita -h, --help      Print this help\n",
    "  kurita run --leader-lease <NAMESPACE>/<NAME> [OPTIONS]\n",
    "                         Propose Remediations until SIGTERM or SIGINT\n",
    "\n",
);

/// The help after the options of `kurita run`.
const HELP_TAIL: &str = concat!(
    "\n",
    "Exit status: 0 on success, 1 when kurita run cannot start or write its log,\n",
    "2 on a usage or output error.\n",
);

/// What the arguments ask for.
#[derive(Debug, PartialEq)]
enum Command {
    /// A text to print on stdout.
    Print(String),
    /// `kurita run`, its configuration checked.
    Run(RunConfig),
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match output(&args, || std::env::var_os("POD_NAME")) {
        Ok(Command::Print(text)) => write_stdout(&text),
        Ok(Command::Run(config)) => kurita::run::run(&config),
        Err(message) => {
            // If stderr itself cannot be written there is nowhere left to report it; the exit
            // code still tells the caller.
            let _ = writeln!(
                io::stderr().lock(),
                "error: {message}\nRun 'kurita --help' for usage."
            );
            ExitCode::from(2)
        }
    }
}

/// The help: the binary's usage, the options of `kurita run` and the exit statuses.
fn help() -> String {
    [HELP_HEAD, cli::RUN_HELP, HELP_TAIL].concat()
}

/// What the binary does for its arguments: the version line with no argument or with `-V` or
/// `--version`, the help with `-h` or `--help`, `kurita run` with the arguments after `run` and
/// `POD_NAME` (read only then), and a usage error for anything else.
fn output(
    args: &[OsString],
    pod_name: impl FnOnce() -> Option<OsString>,
) -> Result<Command, String> {
    let Some((first, rest)) = args.split_first() else {
        return Ok(Command::Print(VERSION_LINE.to_owned()));
    };
    let text = match first.to_str() {
        Some("run") => {
            return cli::parse_run(rest, pod_name().as_deref())
                .map(Command::Run)
                .map_err(|error| error.message().to_owned());
        }
        Some("-V" | "--version") => VERSION_LINE.to_owned(),
        Some("-h" | "--help") => help(),
        _ => {
            return Err(format!(
                "unknown command or option '{}'",
                first.to_string_lossy()
            ));
        }
    };
    match rest.first() {
        None => Ok(Command::Print(text)),
        Some(extra) => Err(format!("unexpected argument '{}'", extra.to_string_lossy())),
    }
}

fn write_stdout(text: &str) -> ExitCode {
    let mut stdout = io::stdout().lock();
    match stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Ok(()) => ExitCode::SUCCESS,
        // The reader went away (`kurita --help | head -n 1`): not an error.
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(
                io::stderr().lock(),
                "error: cannot write to stdout: {error}"
            );
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    fn print(text: &str) -> Result<Command, String> {
        Ok(Command::Print(text.to_owned()))
    }

    fn no_pod() -> Option<OsString> {
        None
    }

    #[test]
    fn prints_the_name_and_the_cargo_version() {
        assert_eq!(
            VERSION_LINE,
            concat!("kurita ", env!("CARGO_PKG_VERSION"), "\n")
        );
        let version = VERSION_LINE
            .strip_prefix("kurita ")
            .and_then(|rest| rest.strip_suffix('\n'));
        assert!(version.is_some_and(|v| !v.is_empty() && !v.contains(char::is_whitespace)));
        assert_eq!(output(&args(&[]), no_pod), print(VERSION_LINE));
        assert_eq!(output(&args(&["--version"]), no_pod), print(VERSION_LINE));
        assert_eq!(output(&args(&["-V"]), no_pod), print(VERSION_LINE));
    }

    #[test]
    fn prints_a_help_that_applies_nothing() {
        let help = help();
        assert_eq!(output(&args(&["--help"]), no_pod), print(&help));
        assert_eq!(output(&args(&["-h"]), no_pod), print(&help));
        assert!(help.starts_with(VERSION_LINE));
        assert!(help.contains("applies nothing"));
        assert!(help.contains(cli::RUN_HELP));
        // Every line the binary writes fits 80 columns; the package's description is Cargo.toml's.
        let description = concat!(env!("CARGO_PKG_DESCRIPTION"), ".");
        assert!(
            help.lines()
                .filter(|line| *line != description)
                .all(|line| line.chars().count() <= 80)
        );
    }

    #[test]
    fn routes_run_to_its_parse_with_pod_name() {
        let run = args(&["run", "--leader-lease", "kurita/kurita-leader"]);
        let config = cli::parse_run(&run[1..], Some("kurita-0".as_ref())).expect("valid");
        assert_eq!(
            output(&run, || Some(OsString::from("kurita-0"))),
            Ok(Command::Run(config))
        );
        // Without POD_NAME, cli's usage error, unchanged.
        let missing = cli::parse_run(&run[1..], None).expect_err("POD_NAME is required");
        assert_eq!(output(&run, no_pod), Err(missing.message().to_owned()));
        // A flag cli does not know is its usage error too.
        let unknown = cli::parse_run(&args(&["--leader"]), Some("kurita-0".as_ref()))
            .expect_err("unknown flag");
        assert_eq!(
            output(&args(&["run", "--leader"]), || Some(OsString::from(
                "kurita-0"
            ))),
            Err(unknown.message().to_owned())
        );
    }

    #[test]
    fn reads_pod_name_only_for_run() {
        let read = std::cell::Cell::new(false);
        let pod = || {
            read.set(true);
            None
        };
        assert_eq!(output(&args(&["--version"]), pod), print(VERSION_LINE));
        assert!(!read.get());
    }

    #[test]
    fn refuses_anything_else() {
        assert_eq!(
            output(&args(&["runs"]), no_pod),
            Err("unknown command or option 'runs'".to_string())
        );
        assert_eq!(
            output(&args(&["--version", "run"]), no_pod),
            Err("unexpected argument 'run'".to_string())
        );
    }

    /// The license texts in LICENSES/ (the REUSE layout, which the OpenSSF Best Practices badge
    /// looks for) are copies of LICENSE-MIT and LICENSE-APACHE: this keeps them the same.
    #[test]
    fn the_licenses_directory_matches_the_license_files() {
        assert_eq!(
            include_bytes!("../LICENSE-MIT").as_slice(),
            include_bytes!("../LICENSES/MIT.txt").as_slice(),
            "LICENSES/MIT.txt differs from LICENSE-MIT"
        );
        assert_eq!(
            include_bytes!("../LICENSE-APACHE").as_slice(),
            include_bytes!("../LICENSES/Apache-2.0.txt").as_slice(),
            "LICENSES/Apache-2.0.txt differs from LICENSE-APACHE"
        );
    }
}
