//! The runtimes that the tests of srepl and of the toy run on.

use srepl::runtime::Runtime;

/// A runtime of the tests.
pub trait Engine: Runtime + Sized {
    /// A runtime, and what its cells write to stdout.
    fn with_output() -> (Self, Output);
}

/// The bytes that the cells of a runtime wrote.
pub struct Output(Box<dyn Fn() -> Vec<u8> + Send + Sync>);

impl Output {
    pub fn text(&self) -> String {
        String::from_utf8((self.0)()).expect("the output is text")
    }
}

#[cfg(feature = "wasmtime")]
mod wasmtime {
    use super::{Engine, Output};
    use srepl::runtime::wasmtime::wasmtime_wasi::WasiCtxBuilder;
    use srepl::runtime::wasmtime::wasmtime_wasi::p2::pipe::MemoryOutputPipe;
    use srepl::runtime::wasmtime::{Options, Wasmtime};

    impl Engine for Wasmtime {
        fn with_output() -> (Wasmtime, Output) {
            let output = MemoryOutputPipe::new(1 << 20);
            let wasi = WasiCtxBuilder::new().stdout(output.clone()).build_p1();
            let runtime = Wasmtime::new(wasi, Options::default()).expect("wasmtime starts");
            (
                runtime,
                Output(Box::new(move || output.contents().to_vec())),
            )
        }
    }
}

#[cfg(feature = "swasm")]
mod swasm {
    use super::{Engine, Output};
    use srepl::runtime::swasm::{Options, Swasm, Wasi};
    use std::fs::{self, File};
    use std::io::{Read, Seek};
    use std::sync::atomic::{AtomicUsize, Ordering};

    impl Engine for Swasm {
        fn with_output() -> (Swasm, Output) {
            let (stdout, output) = file();
            let wasi = Wasi {
                stdout,
                ..Wasi::inherit_stdio().expect("the process has a stdio")
            };
            let options = Options {
                wasi: Some(wasi),
                ..Options::default()
            };
            (Swasm::new(options).expect("swasm starts"), output)
        }
    }

    /// A file to write to, and what it has. A pipe would fill, as no one reads
    /// it while a cell runs.
    fn file() -> (File, Output) {
        static FILES: AtomicUsize = AtomicUsize::new(0);
        let number = FILES.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("srepl-{}-{number}", std::process::id()));
        let file = File::create_new(&path).expect("the file is new");
        let output = File::open(&path).expect("the file is there");
        // It lives while it is open.
        fs::remove_file(&path).expect("the file is there");
        let contents = move || {
            let mut contents = Vec::new();
            (&output).rewind().expect("a file has a start");
            (&output)
                .read_to_end(&mut contents)
                .expect("a file is read");
            contents
        };
        (file, Output(Box::new(contents)))
    }
}

/// Makes a test of each function, which takes the [`Engine`], for each runtime.
#[macro_export]
macro_rules! on_each_runtime {
    ($($case:ident)*) => {
        #[cfg(feature = "wasmtime")]
        mod wasmtime {
            $(#[test]
            fn $case() {
                super::$case::<srepl::runtime::wasmtime::Wasmtime>();
            })*
        }
        #[cfg(feature = "swasm")]
        mod swasm {
            $(#[test]
            fn $case() {
                super::$case::<srepl::runtime::swasm::Swasm>();
            })*
        }
    };
}
