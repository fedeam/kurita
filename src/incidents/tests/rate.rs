//! The log rate: one line a minute per reason, the count of the others, reasons independent.

use super::{T0, time};
use crate::incidents::{LOG_INTERVAL, LogRate, Reason, Verdict};

#[test]
fn one_line_a_minute_with_the_count_of_the_others() {
    let mut rate = LogRate::new();
    assert_eq!(
        rate.admit(Reason::Schema, time(T0)),
        Verdict::Log { unlogged: 0 }
    );
    for second in 0..LOG_INTERVAL {
        assert_eq!(
            rate.admit(Reason::Schema, time(T0 + second)),
            Verdict::Count,
            "{second}"
        );
    }
    assert_eq!(rate.unlogged(Reason::Schema), LOG_INTERVAL);
    assert_eq!(
        rate.admit(Reason::Schema, time(T0 + LOG_INTERVAL)),
        Verdict::Log {
            unlogged: LOG_INTERVAL
        }
    );
    assert_eq!(rate.unlogged(Reason::Schema), 0);
    // The minute counts from the last line.
    assert_eq!(
        rate.admit(Reason::Schema, time(T0 + 2 * LOG_INTERVAL - 1)),
        Verdict::Count
    );
    assert_eq!(
        rate.admit(Reason::Schema, time(T0 + 2 * LOG_INTERVAL)),
        Verdict::Log { unlogged: 1 }
    );
    // Long after, with none in between.
    assert_eq!(
        rate.admit(Reason::Schema, time(T0 + 100 * LOG_INTERVAL)),
        Verdict::Log { unlogged: 0 }
    );
}

#[test]
fn two_reasons_are_independent() {
    let mut rate = LogRate::new();
    for reason in Reason::ALL {
        assert_eq!(
            rate.admit(reason, time(T0)),
            Verdict::Log { unlogged: 0 },
            "{reason:?}"
        );
    }
    for _ in 0..5 {
        assert_eq!(rate.admit(Reason::Name, time(T0 + 1)), Verdict::Count);
    }
    assert_eq!(rate.admit(Reason::Rule, time(T0 + 2)), Verdict::Count);
    assert_eq!(rate.unlogged(Reason::Name), 5);
    assert_eq!(rate.unlogged(Reason::Rule), 1);
    assert_eq!(rate.unlogged(Reason::Version), 0);
    assert_eq!(
        rate.admit(Reason::Name, time(T0 + LOG_INTERVAL)),
        Verdict::Log { unlogged: 5 }
    );
    assert_eq!(rate.unlogged(Reason::Rule), 1);
    assert_eq!(
        rate.admit(Reason::Rule, time(T0 + LOG_INTERVAL)),
        Verdict::Log { unlogged: 1 }
    );
}

#[test]
fn a_clock_set_back_logs_and_restarts_the_minute() {
    let mut rate = LogRate::new();
    assert_eq!(
        rate.admit(Reason::Metadata, time(T0)),
        Verdict::Log { unlogged: 0 }
    );
    assert_eq!(rate.admit(Reason::Metadata, time(T0 + 1)), Verdict::Count);
    assert_eq!(
        rate.admit(Reason::Metadata, time(T0 - 1)),
        Verdict::Log { unlogged: 1 }
    );
    assert_eq!(rate.admit(Reason::Metadata, time(T0)), Verdict::Count);
    assert_eq!(
        rate.admit(Reason::Metadata, time(T0 - 1 + LOG_INTERVAL)),
        Verdict::Log { unlogged: 1 }
    );
}
