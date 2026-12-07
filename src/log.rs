//! kurita's log: one JSON object per line, as kausa's, written through a serializer so that no
//! value can break a line or forge a field (ADR 0008 point 12, proposed).
//!
//! A line is `ts`, `level` and `msg`, then the fields in the alphabetical order of their keys, as
//! kausa's. The message is a fixed text (`&'static str`). A field's value is a number, a closed
//! word (`&'static str`), a namespace or a name that the API server validated, carried by the
//! core's checked types, or the Lease of `--leader-lease`, as its flag was checked: [`Field`] has
//! no constructor that takes a string read from an object at run time. The writer and the time
//! are parameters: nothing here reads the clock or opens standard output; the loop of
//! `kurita run` ([`crate::run`]) gives both.

use std::io::{self, Write};

use serde_json::Value;

use crate::cli::LeaderLease;
use crate::decision::{Namespace, ObjectName};
use crate::remediation::Time;

/// The keys every line starts with. A field with one of them is dropped, so it cannot override
/// them.
pub const RESERVED: [&str; 3] = ["ts", "level", "msg"];

/// A line's level.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    /// `info`.
    Info,
    /// `warn`.
    Warn,
    /// `error`.
    Error,
}

impl Level {
    /// The level's word.
    pub const fn id(self) -> &'static str {
        match self {
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Error => "error",
        }
    }
}

/// One field of a line: a fixed key and a value of one of the kinds below.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Field {
    key: &'static str,
    value: Value,
}

impl Field {
    /// A number: a count, a duration in seconds, a status code.
    pub fn number(key: &'static str, value: u64) -> Field {
        Field {
            key,
            value: Value::from(value),
        }
    }

    /// A closed word: one of a fixed list, such as a reason's or an action's id.
    ///
    /// What holds it closed: the value is a `&'static str`, the crate forbids `unsafe`, and
    /// `clippy.toml` refuses `Box::leak`, `String::leak` and `Vec::leak`, the safe ways to turn
    /// text made at run time into one. A `static` filled at run time (a `OnceLock<String>`, for
    /// example) could still lend run-time text as `&'static str`: the rule forbids that by
    /// review, not by the compiler.
    pub fn word(key: &'static str, value: &'static str) -> Field {
        Field {
            key,
            value: Value::from(value),
        }
    }

    /// A namespace, as the API server validated it (a DNS-1123 label).
    pub fn namespace(key: &'static str, value: &Namespace) -> Field {
        Field {
            key,
            value: Value::from(value.as_str()),
        }
    }

    /// An object's name, as the API server validated it (a DNS-1123 subdomain).
    pub fn name(key: &'static str, value: &ObjectName) -> Field {
        Field {
            key,
            value: Value::from(value.as_str()),
        }
    }

    /// The Lease of `--leader-lease`, as `<namespace>/<name>`: the flag's own value, checked when
    /// it was parsed, never a name read from the Lease.
    pub fn lease(key: &'static str, value: &LeaderLease) -> Field {
        Field {
            key,
            value: Value::from(format!(
                "{}/{}",
                value.namespace().as_str(),
                value.name().as_str()
            )),
        }
    }

    /// The key.
    pub fn key(&self) -> &'static str {
        self.key
    }
}

/// The text of one line, with its line end: `ts`, `level` and `msg`, then the fields by key. A
/// field with a [`RESERVED`] key, or with the key of an earlier field, is dropped.
pub fn format(time: Time, level: Level, msg: &'static str, fields: &[Field]) -> String {
    let mut buffer = String::from("{");
    push(&mut buffer, "ts", &Value::from(time.to_string()));
    buffer.push(',');
    push(&mut buffer, "level", &Value::from(level.id()));
    buffer.push(',');
    push(&mut buffer, "msg", &Value::from(msg));
    let mut sorted: Vec<&Field> = fields.iter().collect();
    // A stable sort: of two fields with one key, the first given stays first, and is kept.
    sorted.sort_by_key(|f| f.key);
    let mut previous: Option<&str> = None;
    for field in sorted {
        if RESERVED.contains(&field.key) || previous == Some(field.key) {
            continue;
        }
        previous = Some(field.key);
        buffer.push(',');
        push(&mut buffer, field.key, &field.value);
    }
    buffer.push_str("}\n");
    buffer
}

/// Writes one line to `out` in a single write, then flushes. The error is returned: the loop
/// decides what a log it cannot write means.
pub fn line<W: Write>(
    out: &mut W,
    time: Time,
    level: Level,
    msg: &'static str,
    fields: &[Field],
) -> io::Result<()> {
    out.write_all(format(time, level, msg, fields).as_bytes())?;
    out.flush()
}

fn push(buffer: &mut String, key: &str, value: &Value) {
    // A string key and a `Value` serialize without failing, with every quote, backslash and
    // control character escaped.
    buffer.push_str(&Value::from(key).to_string());
    buffer.push(':');
    buffer.push_str(&value.to_string());
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn at() -> Time {
        Time::from_unix(1_795_000_000).expect("a time")
    }

    #[test]
    fn the_shape_of_a_line() {
        let namespace = Namespace::new("team-a").expect("a namespace");
        let name = ObjectName::new("kausa.0123456789abcdef.1795000000").expect("a name");
        let text = format(
            at(),
            Level::Warn,
            "the Incident is ignored",
            &[
                Field::word("reason", "too-old"),
                Field::name("name", &name),
                Field::namespace("namespace", &namespace),
                Field::number("age_seconds", 21_600),
            ],
        );
        assert_eq!(
            text,
            "{\"ts\":\"2026-11-18T11:06:40Z\",\"level\":\"warn\",\"msg\":\"the Incident is \
             ignored\",\"age_seconds\":21600,\"name\":\"kausa.0123456789abcdef.1795000000\",\
             \"namespace\":\"team-a\",\"reason\":\"too-old\"}\n"
        );
        for level in [Level::Info, Level::Warn, Level::Error] {
            let value: Value = serde_json::from_str(&format(at(), level, "m", &[])).expect("JSON");
            assert_eq!(value["level"], level.id());
        }
        assert_eq!(
            format(at(), Level::Info, "started", &[]),
            "{\"ts\":\"2026-11-18T11:06:40Z\",\"level\":\"info\",\"msg\":\"started\"}\n"
        );
    }

    #[test]
    fn a_lease_is_named_by_its_checked_flag_value() {
        let config = crate::cli::parse_run(
            &["--leader-lease".into(), "kurita/kurita-leader".into()],
            Some(std::ffi::OsStr::new("kurita-7d9f8b6c5-x2x4z")),
        )
        .expect("valid arguments");
        let text = format(
            at(),
            Level::Info,
            "standby",
            &[Field::lease("lease", config.leader_lease())],
        );
        assert_eq!(
            text,
            "{\"ts\":\"2026-11-18T11:06:40Z\",\"level\":\"info\",\"msg\":\"standby\",\
             \"lease\":\"kurita/kurita-leader\"}\n"
        );
    }

    #[test]
    fn reserved_and_repeated_keys_are_dropped() {
        let text = format(
            at(),
            Level::Info,
            "m",
            &[
                Field::word("level", "error"),
                Field::word("ts", "1970-01-01T00:00:00Z"),
                Field::word("msg", "forged"),
                Field::number("count", 1),
                Field::number("count", 2),
            ],
        );
        assert_eq!(
            text,
            "{\"ts\":\"2026-11-18T11:06:40Z\",\"level\":\"info\",\"msg\":\"m\",\"count\":1}\n"
        );
    }

    #[test]
    fn a_value_cannot_forge_a_line_or_a_field() {
        const HOSTILE: &str = "x\"}\n{\"ts\":\"0\",\"level\":\"error\",\"msg\":\"forged\",\
                               \"admin\":true}\r\u{0}\u{1b}[2J\u{7f}\u{85}\u{2028}\\";
        let text = format(
            at(),
            Level::Info,
            HOSTILE,
            &[Field::word("reason", HOSTILE), Field::word(HOSTILE, "word")],
        );
        // One line: its only line end is the last character, and no raw character below U+0020,
        // which JSON escapes (U+007F and above may stay raw: no JSON reader ends a line there).
        assert!(text.ends_with('\n'));
        assert!(
            !text[..text.len() - 1].contains(|c: char| c < ' '),
            "{text:?}"
        );
        assert_eq!(text.lines().count(), 1);
        // One object with exactly these fields, the hostile text intact inside its own values.
        let value: Value = serde_json::from_str(&text).expect("one JSON object");
        assert_eq!(
            value,
            json!({
                "ts": "2026-11-18T11:06:40Z",
                "level": "info",
                "msg": HOSTILE,
                "reason": HOSTILE,
                HOSTILE: "word",
            })
        );
        // A name from the cluster cannot carry any of it: the checked types refuse it.
        assert_eq!(Namespace::new(HOSTILE), None);
        assert_eq!(ObjectName::new(HOSTILE), None);
        assert_eq!(ObjectName::new("a\nb"), None);
    }

    #[test]
    fn a_line_is_one_write_then_a_flush() {
        /// Records each write and flush.
        #[derive(Default)]
        struct Recorder {
            writes: Vec<Vec<u8>>,
            flushes: usize,
        }
        impl Write for Recorder {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.writes.push(buf.to_vec());
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                self.flushes += 1;
                Ok(())
            }
        }
        let mut out = Recorder::default();
        line(&mut out, at(), Level::Error, "m", &[Field::number("n", 3)]).expect("written");
        assert_eq!(
            out.writes,
            [format(at(), Level::Error, "m", &[Field::number("n", 3)]).into_bytes()]
        );
        assert_eq!(out.flushes, 1);

        /// Fails every write.
        struct Broken;
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::other("closed"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let error = line(&mut Broken, at(), Level::Info, "m", &[]).expect_err("an error");
        assert_eq!(error.to_string(), "closed");
    }
}
