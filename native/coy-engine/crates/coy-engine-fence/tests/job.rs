//! The fence as the core brings it about: its engine is in a job already, and Windows says that a job with rules for windows cannot be put into
//! another. By itself, because a process cannot leave the job that this one goes into.
#![cfg(windows)]

mod support;

#[test]
fn a_program_that_is_in_a_job_goes_behind_the_fence() {
    support::in_a_job();
    support::fill_the_clipboard();
    let within = support::said(false);
    // For the log: which of the two jobs Windows has allowed.
    println!("{}", within["fence"]);
    support::holds(&within);
}
