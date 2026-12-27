//! Says that the Ctrl-C of Windows has no test. `ctrl_c.rs` has the one of Unix.
#![cfg(windows)]

#[test]
#[ignore = "not written: it needs a child with a console of its own"]
fn a_ctrl_c_stops_the_last_runtime_that_asked_for_it() {
    todo!("send a Ctrl-C to a child with a console of its own")
}
