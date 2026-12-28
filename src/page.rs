//! The exports that a page calls in an engine that is a wasm module.
//!
//! The page writes a text in a buffer of [`string_allocate`], gives its address
//! and its length, and frees it. A text that an export answers ends in a NUL, and
//! the page gives it back to `cstr_deallocate`. [`page!`](crate::page!) writes the
//! exports over a [`Page`], which has only values of Rust.
//!
//! [`string_allocate`]: exports::string_allocate
#![expect(unsafe_code, reason = "the page gives addresses, and takes them back")]

use std::ffi::{CString, c_char};
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::{ptr, slice};

use crate::shell::{self, Shell};

/// A session of a language, as a page uses it.
pub trait Page: Sized + 'static {
    /// The REPL of the language, under the shell.
    type Repl: shell::Repl;

    /// Runs once, before anything else, such as to install the handler of a
    /// panic.
    fn init() {}

    /// A session with the program `code` loaded, or none after it showed why.
    /// The code is empty when the page has no program.
    fn open(code: &str, config: Config<'_>) -> Option<Self>;

    /// The shell of the session.
    fn shell(&mut self) -> &mut Shell<Self::Repl>;

    /// The code in the format of the language, or none after it showed why.
    fn format(code: &str) -> Option<String>;

    /// Where the errors of the commands go.
    fn errors() -> impl Write {
        io::stderr()
    }
}

/// What the export `version` needs.
pub trait Version {
    /// The name and the version of the engine, for the help of the page.
    fn version() -> String;
}

/// What the export `repl_coverage` needs.
pub trait Coverage: Page {
    /// The parts of the program that its examples did not run, one
    /// `<start> <end> <kind>` in each line. It is empty when all of it ran, and
    /// none when nothing was measured.
    fn coverage(&self) -> Option<String>;
}

/// What the export `font_face` needs.
pub trait Fonts {
    /// The record of the face `i` of the fonts of the scenes, or none past the
    /// last one: the address and the length of the bytes of the font, the address
    /// and the length of the name of its family, the weight, and 1 for italic.
    fn face(i: u32) -> Option<&'static [u32; 6]>;
}

/// What the page asks of a session: a `key=value` for each entry, with spaces
/// between them.
#[derive(Clone, Copy, Debug)]
pub struct Config<'a>(&'a str);

impl<'a> Config<'a> {
    /// The configuration that `text` has.
    pub fn new(text: &'a str) -> Config<'a> {
        Config(text)
    }

    /// The value of `key`, or none if the page did not give it. A page may give
    /// a key that the engine does not know, so nothing tells of one.
    pub fn get(&self, key: &str) -> Option<&'a str> {
        self.0
            .split_whitespace()
            .filter_map(|entry| entry.split_once('='))
            .find_map(|(name, value)| (name == key).then_some(value))
    }
}

/// Runs [`Page::init`] in the first call. An export that a language writes
/// besides those of [`page!`](crate::page!) starts with it.
pub fn init<P: Page>() {
    static DONE: AtomicBool = AtomicBool::new(false);
    if !DONE.swap(true, Ordering::Relaxed) {
        P::init();
    }
}

/// The text that the page wrote at `ptr`. What is not UTF-8 in it becomes the
/// replacement character.
///
/// # Safety
///
/// The page wrote the `len` bytes at `ptr`, in a buffer of
/// [`exports::string_allocate`].
pub unsafe fn text(ptr: *const u8, len: usize) -> String {
    assert!(!ptr.is_null(), "the page gave no text");
    // SAFETY: the caller has the bytes.
    let bytes = unsafe { slice::from_raw_parts(ptr, len) };
    String::from_utf8_lossy(bytes).into_owned()
}

/// The answer of an export that gives a text, which the page gives back to
/// `cstr_deallocate`. None is 0, and so is a text with a NUL, which the page can
/// not read, after an error on stderr.
pub fn c_string(text: Option<String>) -> *mut c_char {
    match text.map(CString::new) {
        Some(Ok(text)) => text.into_raw(),
        Some(Err(_)) => {
            eprintln!("the text has a NUL byte, which the page can not read");
            ptr::null_mut()
        }
        None => ptr::null_mut(),
    }
}

/// Writes the exports that a page calls over a type that implements [`Page`].
///
/// `srepl::page!(Lang)` writes the ones that every engine has: `repl_new`,
/// `repl_run`, `repl_destroy`, `format`, `string_allocate`, `string_deallocate`
/// and `cstr_deallocate`. The page looks at which of the others exist, so the
/// macro takes their names: `srepl::page!(Lang: version, repl_ready)`.
///
/// - `version` needs a [`Version`];
/// - `repl_ready` and `repl_complete` answer the keys Enter and Tab with the
///   shell;
/// - `repl_coverage` needs a [`Coverage`];
/// - `font_face` needs a [`Fonts`].
///
/// An engine is one crate of the type `cdylib` that calls it once.
#[macro_export]
macro_rules! page {
    ($page:ty $(: $($export:ident),+ $(,)?)?) => {
        const _: () = {
            use $crate::page::exports;
            use ::std::ffi::c_char;

            #[unsafe(no_mangle)]
            extern "C" fn string_allocate(size: usize) -> *mut u8 {
                $crate::page::init::<$page>();
                exports::string_allocate(size)
            }

            #[unsafe(no_mangle)]
            extern "C" fn string_deallocate(ptr: *mut u8, size: usize) {
                // SAFETY: the page gives back what `string_allocate` gave it.
                unsafe { exports::string_deallocate(ptr, size) }
            }

            #[unsafe(no_mangle)]
            extern "C" fn cstr_deallocate(ptr: *mut c_char) {
                // SAFETY: the page gives back what an export answered.
                unsafe { exports::cstr_deallocate(ptr) }
            }

            #[unsafe(no_mangle)]
            extern "C" fn repl_new(
                code: *const u8,
                code_len: usize,
                config: *const u8,
                config_len: usize,
            ) -> *mut $page {
                // SAFETY: the page wrote the two texts.
                unsafe { exports::repl_new(code, code_len, config, config_len) }
            }

            #[unsafe(no_mangle)]
            extern "C" fn repl_run(repl: *mut $page, input: *const u8, len: usize) -> i32 {
                // SAFETY: the page wrote the text, and `repl_new` gave the session.
                unsafe { exports::repl_run(repl, input, len) }
            }

            #[unsafe(no_mangle)]
            extern "C" fn repl_destroy(repl: *mut $page) {
                // SAFETY: `repl_new` gave the session, which the page forgets.
                unsafe { exports::repl_destroy(repl) }
            }

            #[unsafe(no_mangle)]
            extern "C" fn format(code: *const u8, len: usize) -> *mut c_char {
                // SAFETY: the page wrote the text.
                unsafe { exports::format::<$page>(code, len) }
            }

            $($($crate::page!(@export $export $page);)+)?
        };
    };
    (@export version $page:ty) => {
        #[unsafe(no_mangle)]
        extern "C" fn version() -> *mut c_char {
            $crate::page::init::<$page>();
            $crate::page::c_string(Some(<$page as $crate::page::Version>::version()))
        }
    };
    (@export repl_ready $page:ty) => {
        #[unsafe(no_mangle)]
        extern "C" fn repl_ready(
            repl: *mut $page,
            input: *const u8,
            len: usize,
            cursor: usize,
        ) -> i32 {
            // SAFETY: the page wrote the text, and `repl_new` gave the session.
            unsafe { exports::repl_ready(repl, input, len, cursor) }
        }
    };
    (@export repl_complete $page:ty) => {
        #[unsafe(no_mangle)]
        extern "C" fn repl_complete(
            repl: *mut $page,
            input: *const u8,
            len: usize,
            cursor: usize,
        ) -> *mut c_char {
            // SAFETY: the page wrote the text, and `repl_new` gave the session.
            unsafe { exports::repl_complete(repl, input, len, cursor) }
        }
    };
    (@export repl_coverage $page:ty) => {
        #[unsafe(no_mangle)]
        extern "C" fn repl_coverage(repl: *mut $page) -> *mut c_char {
            // SAFETY: `repl_new` gave the session.
            unsafe { exports::repl_coverage(repl) }
        }
    };
    (@export font_face $page:ty) => {
        #[unsafe(no_mangle)]
        extern "C" fn font_face(i: u32) -> *const [u32; 6] {
            $crate::page::init::<$page>();
            <$page as $crate::page::Fonts>::face(i)
                .map_or(::std::ptr::null(), |face| face as *const _)
        }
    };
}

/// What the exports do, which [`page!`](crate::page!) calls.
///
/// The ones that take a session panic if it is null, but for
/// [`repl_destroy`](exports::repl_destroy).
#[doc(hidden)]
pub mod exports {
    use std::alloc::{self, Layout};
    use std::fmt::Write as _;

    use super::*;
    use crate::shell::{Completion, Enter, Status};

    fn layout(size: usize) -> Layout {
        Layout::from_size_align(size, 1).expect("a text is smaller than the memory")
    }

    /// A buffer of `size` bytes, where the page writes a text.
    pub fn string_allocate(size: usize) -> *mut u8 {
        if size == 0 {
            return ptr::NonNull::dangling().as_ptr();
        }
        let layout = layout(size);
        // SAFETY: the size is not 0.
        let ptr = unsafe { alloc::alloc(layout) };
        if ptr.is_null() {
            alloc::handle_alloc_error(layout);
        }
        ptr
    }

    /// # Safety
    ///
    /// `ptr` came from [`string_allocate`] with this size, and is given back
    /// once.
    pub unsafe fn string_deallocate(ptr: *mut u8, size: usize) {
        if size != 0 {
            // SAFETY: the caller has a buffer of `string_allocate`.
            unsafe { alloc::dealloc(ptr, layout(size)) };
        }
    }

    /// # Safety
    ///
    /// `ptr` came from [`c_string`], and is given back once.
    pub unsafe fn cstr_deallocate(ptr: *mut c_char) {
        assert!(!ptr.is_null(), "the page gave back no text");
        // SAFETY: the caller has a text of `c_string`.
        drop(unsafe { CString::from_raw(ptr) });
    }

    /// # Safety
    ///
    /// The page wrote the two texts, as [`text`] asks.
    pub unsafe fn repl_new<P: Page>(
        code: *const u8,
        code_len: usize,
        config: *const u8,
        config_len: usize,
    ) -> *mut P {
        init::<P>();
        // SAFETY: the caller has the texts.
        let (code, config) = unsafe { (text(code, code_len), text(config, config_len)) };
        match P::open(&code, Config::new(&config)) {
            Some(page) => Box::into_raw(Box::new(page)),
            None => ptr::null_mut(),
        }
    }

    /// The session at `repl`.
    ///
    /// # Safety
    ///
    /// `repl` is null or came from [`repl_new`], and is the only use of the
    /// session. The page calls one export at a time.
    unsafe fn session<'a, P: Page>(repl: *mut P) -> &'a mut P {
        // SAFETY: the caller has the session.
        unsafe { repl.as_mut() }.expect("the page has a session")
    }

    /// 0 if the input ran, 1 if it failed, and 2 if the session is over.
    ///
    /// # Safety
    ///
    /// As [`text`] and [`repl_ready`] ask.
    pub unsafe fn repl_run<P: Page>(repl: *mut P, input: *const u8, len: usize) -> i32 {
        // SAFETY: the caller has the session and the text.
        let (page, input) = unsafe { (session(repl), text(input, len)) };
        let (mut out, mut errors) = (io::stdout(), P::errors());
        // Rust keeps a line that has no end yet, and the cells write past it.
        let status = page
            .shell()
            .run(&input, &mut out, &mut errors)
            .and_then(|status| {
                out.flush()?;
                errors.flush()?;
                Ok(status)
            })
            .expect("the page takes the text of a command");
        match status {
            Status::Ok => 0,
            Status::Error => 1,
            Status::Quit(_) => 2,
        }
    }

    /// -1 to run the input, or the spaces of the line that Enter opens.
    ///
    /// # Safety
    ///
    /// The page wrote the text, as [`text`] asks, and `repl` came from
    /// [`repl_new`] and was not given to [`repl_destroy`].
    pub unsafe fn repl_ready<P: Page>(
        repl: *mut P,
        input: *const u8,
        len: usize,
        cursor: usize,
    ) -> i32 {
        // SAFETY: the caller has the session and the text.
        let (page, input) = unsafe { (session(repl), text(input, len)) };
        match page.shell().enter(&input, cursor) {
            Enter::Run => -1,
            Enter::Open(spaces) => i32::try_from(spaces).expect("a line fits in the memory"),
        }
    }

    /// `c <start>` with a candidate in each line after it, `i <spaces>`, or 0.
    ///
    /// # Safety
    ///
    /// As [`repl_ready`] asks.
    pub unsafe fn repl_complete<P: Page>(
        repl: *mut P,
        input: *const u8,
        len: usize,
        cursor: usize,
    ) -> *mut c_char {
        // SAFETY: the caller has the session and the text.
        let (page, input) = unsafe { (session(repl), text(input, len)) };
        c_string(match page.shell().complete(&input, cursor) {
            Completion::Nothing => None,
            Completion::Indent(spaces) => Some(format!("i {spaces}")),
            Completion::Candidates { start, names } => {
                let mut answer = format!("c {start}");
                for name in names {
                    write!(answer, "\n{name}").expect("a String takes any text");
                }
                Some(answer)
            }
        })
    }

    /// 0 when nothing was measured.
    ///
    /// # Safety
    ///
    /// `repl` is as [`repl_ready`] asks.
    pub unsafe fn repl_coverage<P: Coverage>(repl: *mut P) -> *mut c_char {
        // SAFETY: the caller has the session.
        c_string(unsafe { session(repl) }.coverage())
    }

    /// Frees the session. Null does nothing, as `repl_new` gives it when it has
    /// no session.
    ///
    /// # Safety
    ///
    /// `repl` is null, or as [`repl_ready`] asks, and is given once.
    pub unsafe fn repl_destroy<P: Page>(repl: *mut P) {
        if !repl.is_null() {
            // SAFETY: the caller has the session, and gives it up.
            drop(unsafe { Box::from_raw(repl) });
        }
    }

    /// # Safety
    ///
    /// The page wrote the text, as [`super::text`] asks.
    pub unsafe fn format<P: Page>(code: *const u8, len: usize) -> *mut c_char {
        init::<P>();
        // SAFETY: the caller has the text.
        c_string(P::format(&unsafe { text(code, len) }))
    }
}
