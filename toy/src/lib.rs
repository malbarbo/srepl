//! A small sequential language that tests srepl.
//!
//! It has what a cell can pass to another, which is numbers, functions and
//! records, and the two ways of taking a name again: `let` and `fn`, which
//! code already written does not see, and `var` and `def`, which it does. See
//! [`syntax`].

pub mod check;
pub mod compile;
pub mod eval;
pub mod generate;
pub mod repl;
pub mod syntax;

use std::fmt;

/// Why an input is not one of the language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal(pub String);

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refusal {}
