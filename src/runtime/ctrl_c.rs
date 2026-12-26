//! Ctrl-C, which stops the code of the last runtime that asked for it.
#![expect(
    unsafe_code,
    reason = "the handler of a signal is installed with a C call"
)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use wasmtime::Engine;

/// The engine that a Ctrl-C interrupts.
static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);
static INSTALLED: AtomicBool = AtomicBool::new(false);

/// What a Ctrl-C does: in a signal handler on Unix, on a thread of its own on
/// Windows.
fn ctrl_c() {
    // The lock is held only while `interrupts` puts an engine there. A handler
    // that waited for the thread it interrupted would never return.
    if let Ok(engine) = ENGINE.try_lock()
        && let Some(engine) = engine.as_ref()
    {
        engine.increment_epoch();
    }
}

/// From now on a Ctrl-C moves the epoch of `engine`, and of no other. The
/// first call installs the handler.
pub(super) fn interrupts(engine: &Engine) {
    let before = ENGINE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .replace(engine.clone());
    // Out of the lock, as it can free a whole engine.
    drop(before);
    if !INSTALLED.swap(true, Ordering::Relaxed) {
        install();
    }
}

#[cfg(unix)]
fn install() {
    // SAFETY: the handler only tries a lock and adds to an atomic, which are
    // safe in a signal handler.
    unsafe {
        libc::signal(libc::SIGINT, on_sigint as *const () as libc::sighandler_t);
    }
}

#[cfg(unix)]
extern "C" fn on_sigint(_: libc::c_int) {
    ctrl_c();
}

// The `signal` of the C runtime puts the default handler back before it calls
// this one, so a second Ctrl-C would end the process.
#[cfg(windows)]
fn install() {
    // SAFETY: the handler has the type that the call asks for, and lives for
    // as long as the process.
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(on_ctrl), 1);
    }
}

/// Ctrl-C only: Ctrl-Break and closing the console end the process.
#[cfg(windows)]
unsafe extern "system" fn on_ctrl(kind: u32) -> windows_sys::core::BOOL {
    if kind != windows_sys::Win32::System::Console::CTRL_C_EVENT {
        return 0;
    }
    ctrl_c();
    1
}
