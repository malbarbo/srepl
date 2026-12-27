//! The functions that a language gives to its cells.
//!
//! The type of a function in wasm comes from its type in Rust, so the two can
//! not differ.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use wasmparser::ValType;

/// The error with which a function of the host ends a cell, as
/// [`Why::Exit`](crate::runtime::Why::Exit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exit(pub i32);

/// A function that a cell can import, which sees the state `T` of a
/// [`Wamr`](super::Wamr).
pub struct HostFunction<T> {
    pub(super) module: String,
    pub(super) name: String,
    pub(super) params: &'static [ValType],
    pub(super) results: &'static [ValType],
    call: TypedCall<T>,
}

type TypedCall<T> = Box<dyn Fn(&mut [u8], &mut T, &mut [u64]) -> Result<(), Exit>>;

impl<T> HostFunction<T> {
    /// The function `name` of the module `module`, which calls `f` with the
    /// memory that the cell exports as `memory`, the state, and the arguments in
    /// a tuple. The memory is empty if the cell has none. A panic of `f` ends the
    /// process.
    pub fn new<P: Params, R: HostResult>(
        module: impl Into<String>,
        name: impl Into<String>,
        f: impl Fn(&mut [u8], &mut T, P) -> Result<R, Exit> + 'static,
    ) -> HostFunction<T> {
        HostFunction {
            module: module.into(),
            name: name.into(),
            params: P::TYPES,
            results: R::TYPES,
            call: Box::new(move |memory, state, slots| {
                let result = f(memory, state, P::read(slots))?;
                if let (Some(slot), Some(value)) = (slots.first_mut(), result.slot()) {
                    *slot = value;
                }
                Ok(())
            }),
        }
    }

    /// The function over `state`, without the type of it.
    pub(super) fn bind(self, state: Rc<RefCell<T>>) -> HostCall
    where
        T: 'static,
    {
        HostCall(Box::new(move |memory, slots| {
            (self.call)(memory, &mut state.borrow_mut(), slots)
        }))
    }
}

impl<T> fmt::Debug for HostFunction<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HostFunction({}.{})", self.module, self.name)
    }
}

/// A function with its state. It takes the memory, and a slot for each argument,
/// or one if there is none. The result goes into the first.
pub(super) struct HostCall(Box<BoundCall>);

type BoundCall = dyn Fn(&mut [u8], &mut [u64]) -> Result<(), Exit>;

impl HostCall {
    pub(super) fn call(&self, memory: &mut [u8], slots: &mut [u64]) -> Result<(), Exit> {
        (self.0)(memory, slots)
    }
}

mod sealed {
    pub trait Sealed {}
}
use sealed::Sealed;

/// A number of wasm.
pub trait Number: Sealed + Copy {
    #[doc(hidden)]
    const TYPE: ValType;
    #[doc(hidden)]
    fn from_slot(slot: u64) -> Self;
    #[doc(hidden)]
    fn to_slot(self) -> u64;
}

macro_rules! numbers {
    ($($number:ty, $ty:ident, |$slot:ident| $from:expr, |$value:ident| $to:expr;)*) => {$(
        impl Sealed for $number {}
        impl Number for $number {
            const TYPE: ValType = ValType::$ty;
            fn from_slot($slot: u64) -> $number { $from }
            fn to_slot(self) -> u64 { let $value = self; $to }
        }
        impl HostResult for $number {
            const TYPES: &'static [ValType] = &[ValType::$ty];
            fn slot(self) -> Option<u64> { Some(self.to_slot()) }
        }
    )*};
}
numbers! {
    i32, I32, |slot| slot as i32, |value| u64::from(value as u32);
    i64, I64, |slot| slot as i64, |value| value as u64;
    f32, F32, |slot| f32::from_bits(slot as u32), |value| u64::from(value.to_bits());
    f64, F64, |slot| f64::from_bits(slot), |value| value.to_bits();
}

/// What a [`HostFunction`] returns: a [`Number`], or `()`.
pub trait HostResult: Sealed {
    #[doc(hidden)]
    const TYPES: &'static [ValType];
    #[doc(hidden)]
    fn slot(self) -> Option<u64>;
}

impl HostResult for () {
    const TYPES: &'static [ValType] = &[];
    fn slot(self) -> Option<u64> {
        None
    }
}

/// The parameters of a [`HostFunction`]: a tuple of up to 8 [`Number`]s.
pub trait Params: Sealed {
    #[doc(hidden)]
    const TYPES: &'static [ValType];
    #[doc(hidden)]
    fn read(slots: &[u64]) -> Self;
}

// Also what a function with no result returns.
impl Sealed for () {}
impl Params for () {
    const TYPES: &'static [ValType] = &[];
    fn read(_: &[u64]) {}
}

macro_rules! params {
    ($($param:ident $index:tt),*) => {
        impl<$($param: Number),*> Sealed for ($($param,)*) {}
        impl<$($param: Number),*> Params for ($($param,)*) {
            const TYPES: &'static [ValType] = &[$($param::TYPE),*];
            fn read(slots: &[u64]) -> Self {
                ($($param::from_slot(slots[$index]),)*)
            }
        }
    };
}
params!(A 0);
params!(A 0, B 1);
params!(A 0, B 1, C 2);
params!(A 0, B 1, C 2, D 3);
params!(A 0, B 1, C 2, D 3, E 4);
params!(A 0, B 1, C 2, D 3, E 4, F 5);
params!(A 0, B 1, C 2, D 3, E 4, F 5, G 6);
params!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);
