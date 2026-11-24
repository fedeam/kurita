//! kurita: a planned companion to kausa that proposes remediations for the Kubernetes incidents
//! kausa detects.
//!
//! Repository skeleton. The binary prints its version (or a short help) and exits; nothing reads a
//! cluster, and nothing is proposed or applied yet.

use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;

const VERSION_LINE: &str = concat!(env!("CARGO_PKG_NAME"), " ", env!("CARGO_PKG_VERSION"), "\n");

const HELP: &str = concat!(
    env!("CARGO_PKG_NAME"),
    " ",
    env!("CARGO_PKG_VERSION"),
    "\n",
    env!("CARGO_PKG_DESCRIPTION"),
    ".\n",
    "\n",
    "Status: repository skeleton. Only --help and --version work; nothing reads a\n",
    "cluster, and nothing is proposed or applied yet.\n",
    "\n",
    "Usage:\n",
    "  kurita                 Print the version\n",
    "  kurita -V, --version   Print the version\n",
    "  kurita -h, --help      Print this help\n",
    "\n",
    "Exit status: 0 on success, 2 on a usage or output error.\n",
);

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match output(&args) {
        Ok(text) => write_stdout(text),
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

/// What the binary prints for its arguments: the version line with no argument or with `-V` or
/// `--version`, the help with `-h` or `--help`, and a usage error for anything else.
fn output(args: &[OsString]) -> Result<&'static str, String> {
    let Some((first, rest)) = args.split_first() else {
        return Ok(VERSION_LINE);
    };
    let text = match first.to_str() {
        Some("-V" | "--version") => VERSION_LINE,
        Some("-h" | "--help") => HELP,
        _ => {
            return Err(format!(
                "unknown command or option '{}'",
                first.to_string_lossy()
            ));
        }
    };
    match rest.first() {
        None => Ok(text),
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
        assert_eq!(output(&args(&[])), Ok(VERSION_LINE));
        assert_eq!(output(&args(&["--version"])), Ok(VERSION_LINE));
        assert_eq!(output(&args(&["-V"])), Ok(VERSION_LINE));
    }

    #[test]
    fn prints_a_help_that_promises_nothing() {
        assert_eq!(output(&args(&["--help"])), Ok(HELP));
        assert_eq!(output(&args(&["-h"])), Ok(HELP));
        assert!(HELP.starts_with(VERSION_LINE));
        assert!(HELP.contains("nothing is proposed or applied yet"));
    }

    #[test]
    fn refuses_anything_else() {
        assert_eq!(
            output(&args(&["run"])),
            Err("unknown command or option 'run'".to_string())
        );
        assert_eq!(
            output(&args(&["--version", "run"])),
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
