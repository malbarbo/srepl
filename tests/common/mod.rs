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

#[cfg(feature = "native")]
mod native {
    use super::{Engine, Output};
    use srepl::runtime::native::wasmtime_wasi::WasiCtxBuilder;
    use srepl::runtime::native::wasmtime_wasi::p2::pipe::MemoryOutputPipe;
    use srepl::runtime::native::{Options, Wasmtime};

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

/// Makes a test of each function, which takes the [`Engine`], for each runtime.
#[macro_export]
macro_rules! on_each_runtime {
    ($($case:ident)*) => {
        #[cfg(feature = "native")]
        mod wasmtime {
            $(#[test]
            fn $case() {
                super::$case::<srepl::runtime::native::Wasmtime>();
            })*
        }
    };
}
