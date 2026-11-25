//! The rate of the log of ignored Incidents (0008 point 1): at most one line a minute per reason,
//! and the others of that minute counted without a line. A writer of Incidents can make as many as
//! it likes, and a relist evaluates each again.

use super::parse::Reason;
use crate::remediation::Time;

/// The shortest time between two log lines of one reason, in seconds.
pub const LOG_INTERVAL: u64 = 60;

/// Whether one ignored Incident is logged.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    /// Log it, with the count of the others of its reason not logged since the last line.
    Log {
        /// Ignored Incidents of this reason not logged since its last line.
        unlogged: u64,
    },
    /// Do not log it; it is counted for the next line.
    Count,
}

/// The last line and the count not logged since, per reason. Holds a fixed number of values,
/// whatever the number of Incidents.
#[derive(Clone, Debug, Default)]
pub struct LogRate {
    reasons: [Entry; Reason::ALL.len()],
}

#[derive(Clone, Copy, Debug, Default)]
struct Entry {
    logged_at: Option<Time>,
    unlogged: u64,
}

impl LogRate {
    /// No line logged yet.
    pub fn new() -> LogRate {
        LogRate::default()
    }

    /// Whether an Incident ignored for `reason` at `now` is logged: when no line of that reason
    /// was logged in the [`LOG_INTERVAL`] before `now`. A `now` before the last line's (a clock
    /// set back) logs, and the interval counts from it.
    ///
    /// `now` is always kurita's own clock, never a time read from an Incident: a writer of
    /// Incidents would otherwise choose when a line is written.
    pub fn admit(&mut self, reason: Reason, now: Time) -> Verdict {
        let entry = &mut self.reasons[index(reason)];
        let due = entry
            .logged_at
            .is_none_or(|at| now.since(at).is_none_or(|elapsed| elapsed >= LOG_INTERVAL));
        if due {
            let unlogged = entry.unlogged;
            *entry = Entry {
                logged_at: Some(now),
                unlogged: 0,
            };
            Verdict::Log { unlogged }
        } else {
            entry.unlogged = entry.unlogged.saturating_add(1);
            Verdict::Count
        }
    }

    /// The Incidents of `reason` not logged since its last line.
    pub fn unlogged(&self, reason: Reason) -> u64 {
        self.reasons[index(reason)].unlogged
    }
}

fn index(reason: Reason) -> usize {
    match reason {
        Reason::Version => 0,
        Reason::Metadata => 1,
        Reason::Schema => 2,
        Reason::Vocabulary => 3,
        Reason::Name => 4,
        Reason::Rule => 5,
    }
}
