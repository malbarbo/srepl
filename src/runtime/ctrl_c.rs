//! Ctrl-C, which stops the code of the last runtime that asked for it.
#![expect(
    unsafe_code,
    reason = "the handler of a signal is installed with a C call"
)]

#[cfg(feature = "swasm")]
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

/// What a Ctrl-C stops.
pub(super) enum Target {
    /// The code of an engine of wasmtime, whose epoch moves.
    #[cfg(feature = "wasmtime")]
    Engine(wasmtime::Engine),
    /// The code that looks at a flag, which becomes `true`.
    #[cfg(feature = "swasm")]
    Flag(Arc<AtomicBool>),
}

static TARGET: Mutex<Option<Target>> = Mutex::new(None);
static INSTALLED: AtomicBool = AtomicBool::new(false);

/// What a Ctrl-C does: in a signal handler on Unix, on a thread of its own on
/// Windows.
fn ctrl_c() {
    // The lock is held only while `interrupts` puts a target there. A handler
    // that waited for the thread it interrupted would never return.
    if let Ok(target) = TARGET.try_lock()
        && let Some(target) = target.as_ref()
    {
        match target {
            #[cfg(feature = "wasmtime")]
            Target::Engine(engine) => engine.increment_epoch(),
            #[cfg(feature = "swasm")]
            Target::Flag(flag) => flag.store(true, Ordering::Relaxed),
        }
    }
}

/// From now on a Ctrl-C stops `target`, and nothing else. The first call
/// installs the handler.
pub(super) fn interrupts(target: Target) {
    let before = TARGET
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .replace(target);
    // Out of the lock, as it can free a whole engine.
    drop(before);
    if !INSTALLED.swap(true, Ordering::Relaxed) {
        install();
    }
}

#[cfg(unix)]
fn install() {
    // SAFETY: the handler only tries a lock and writes an atomic, which are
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
