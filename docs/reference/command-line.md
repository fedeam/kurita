# Command line

Every argument the `kurita` binary accepts and every exit status it returns, as of 2026-11-24.
The binary is a skeleton: it reads no file, no environment variable and no cluster.

## Usage

| Command | Output (stdout) |
|---|---|
| `kurita` | The version line: `kurita <version>` |
| `kurita -V`, `kurita --version` | The version line |
| `kurita -h`, `kurita --help` | The version line, a one-line description, the status and this usage |

Anything else (an unknown option, a command such as `run`, or a second argument after `--version`
or `--help`) prints an error and a pointer to `--help` on stderr.

The image's entry point is the binary and its default argument is `--version`, so
`docker run <image>` prints the version line.

## Exit status

| Status | Meaning |
|---|---|
| `0` | The output was written, or the reader closed the pipe first (`kurita --help \| head -n 1`) |
| `2` | A usage error, or stdout could not be written |
