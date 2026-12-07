//! Cancel safety: every script of the fake server, run with the future of [`Source::next`]
//! dropped after each poll, and in a `select!` beside a timer that wins every second, gives the
//! same events at the same times and the same requests as when the future is awaited to its end.

use super::server::{Mode, SCRIPTS, run};

#[tokio::test(start_paused = true)]
async fn dropping_the_future_after_each_poll_changes_nothing() {
    for (name, script) in SCRIPTS {
        let straight = run(&script(), Mode::Straight).await;
        assert!(!straight.events.is_empty(), "{name}");
        let dropped = run(&script(), Mode::DroppedEachPoll).await;
        assert_eq!(dropped, straight, "{name}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_select_that_drops_the_future_whenever_its_timer_wins_changes_nothing() {
    for (name, script) in SCRIPTS {
        let straight = run(&script(), Mode::Straight).await;
        let selected = run(&script(), Mode::Selected).await;
        assert_eq!(selected, straight, "{name}");
    }
}
