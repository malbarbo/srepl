//! What an input means, by walking its syntax. It uses no wasm and no types,
//! so that it can not be wrong in the way the compiler is.

use std::cell::{Cell, RefCell};
use std::fmt::Write;
use std::rc::Rc;

use crate::syntax::{Expr, Function, Op, Phrase};

/// Why an evaluation did not end. The names and the output of the phrases
/// before it stay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The phrase `fail`.
    Failed,
    /// It took more steps than it was given.
    TooLong,
}

/// The state that the phrases left.
#[derive(Default)]
pub struct Evaluator {
    names: Names,
    /// Counts the phrases.
    now: u64,
    /// The steps that are left.
    steps: Cell<u64>,
    /// How many times code read a definition whose name had been taken again.
    pub old_kept: Cell<usize>,
    /// How many times code read what was written after the code was.
    pub new_seen: Cell<usize>,
}

/// The names in scope, the last one first. A function keeps the ones it was
/// written with.
type Names = Option<Rc<Name>>;

struct Name {
    name: String,
    meaning: Meaning,
    before: Names,
}

enum Meaning {
    Value(Rc<Slot>),
    Type(Rc<RecordType>),
}

struct Slot {
    value: RefCell<Value>,
    /// The phrase that wrote it.
    written: Cell<u64>,
    /// Another definition took the name.
    replaced: Cell<bool>,
    /// A `def`, which another `def` writes to.
    def: bool,
}

struct RecordType {
    name: String,
    parent: Option<Rc<RecordType>>,
    /// The fields of the parent, and then its own.
    fields: Vec<String>,
}

#[derive(Clone)]
enum Value {
    Int(i64),
    Fn(Rc<Closure>),
    Record(Rc<RecordType>, Rc<Vec<Value>>),
}

struct Closure {
    params: Vec<String>,
    body: Rc<Expr>,
    names: Names,
    /// The phrase that made it.
    made: u64,
}

fn with(names: &Names, name: &str, meaning: Meaning) -> Names {
    Some(Rc::new(Name {
        name: name.to_string(),
        meaning,
        before: names.clone(),
    }))
}

fn find<'a>(names: &'a Names, name: &str) -> &'a Meaning {
    let mut at = names;
    while let Some(entry) = at {
        if entry.name == name {
            return &entry.meaning;
        }
        at = &entry.before;
    }
    panic!("the checker let `{name}` pass");
}

fn find_type(names: &Names, name: &str) -> Rc<RecordType> {
    match find(names, name) {
        Meaning::Type(ty) => ty.clone(),
        Meaning::Value(_) => panic!("the checker let `{name}` pass"),
    }
}

impl Evaluator {
    /// Runs the phrases in order, in at most `steps`, and returns what they
    /// show.
    pub fn run(&mut self, phrases: &[Phrase], steps: u64) -> Result<String, Stop> {
        self.steps.set(steps);
        let mut out = String::new();
        for phrase in phrases {
            self.now += 1;
            self.phrase(phrase, &mut out)?;
        }
        Ok(out)
    }

    fn phrase(&mut self, phrase: &Phrase, out: &mut String) -> Result<(), Stop> {
        match phrase {
            Phrase::Type {
                name,
                parent,
                fields,
            } => {
                let parent = parent.as_ref().map(|p| find_type(&self.names, p));
                let mut all = parent.as_ref().map_or(Vec::new(), |p| p.fields.clone());
                all.extend(fields.iter().map(|f| f.name.clone()));
                let ty = Rc::new(RecordType {
                    name: name.clone(),
                    parent,
                    fields: all,
                });
                self.names = with(&self.names, name, Meaning::Type(ty));
            }
            Phrase::Let(name, value) | Phrase::Var(name, value) => {
                let value = self.top(value)?;
                self.define(name, value, false);
            }
            Phrase::Fn(function) => {
                let value = self.function(function, self.names.clone());
                self.define(&function.name, value, false);
            }
            Phrase::Assign(name, value) => {
                let value = self.top(value)?;
                self.write(name, value);
            }
            Phrase::Def(function) => {
                if !self.is_def(&function.name) {
                    // The body can name the function itself.
                    self.define(&function.name, Value::Int(0), true);
                }
                let value = self.function(function, self.names.clone());
                self.write(&function.name, value);
            }
            Phrase::Show(value) => {
                show(&self.top(value)?, out);
                out.push('\n');
            }
            Phrase::Fail => return Err(Stop::Failed),
        }
        Ok(())
    }

    fn function(&self, function: &Function, names: Names) -> Value {
        Value::Fn(Rc::new(Closure {
            params: function.params.iter().map(|p| p.name.clone()).collect(),
            body: function.body.clone(),
            names,
            made: self.now,
        }))
    }

    fn slot(&self, name: &str) -> Option<&Rc<Slot>> {
        let mut at = &self.names;
        while let Some(entry) = at {
            match &entry.meaning {
                Meaning::Value(slot) if entry.name == name => return Some(slot),
                _ => at = &entry.before,
            }
        }
        None
    }

    fn is_def(&self, name: &str) -> bool {
        self.slot(name).is_some_and(|slot| slot.def)
    }

    fn define(&mut self, name: &str, value: Value, def: bool) {
        if let Some(slot) = self.slot(name) {
            slot.replaced.set(true);
        }
        let slot = Slot {
            value: RefCell::new(value),
            written: Cell::new(self.now),
            replaced: Cell::new(false),
            def,
        };
        self.names = with(&self.names, name, Meaning::Value(Rc::new(slot)));
    }

    fn write(&self, name: &str, value: Value) {
        let Meaning::Value(slot) = find(&self.names, name) else {
            panic!("the checker let `{name}` pass");
        };
        slot.value.replace(value);
        slot.written.set(self.now);
    }

    /// The value of an expression of a phrase.
    fn top(&self, expr: &Expr) -> Result<Value, Stop> {
        self.eval(expr, &self.names, self.now)
    }

    /// The value of `expr` in code that the phrase `made` wrote.
    fn eval(&self, expr: &Expr, names: &Names, made: u64) -> Result<Value, Stop> {
        let steps = self.steps.get();
        self.steps.set(steps.checked_sub(1).ok_or(Stop::TooLong)?);
        let all = |exprs: &[Expr]| -> Result<Vec<Value>, Stop> {
            exprs.iter().map(|e| self.eval(e, names, made)).collect()
        };
        Ok(match expr {
            Expr::Int(n) => Value::Int(*n),
            Expr::Name(name) => {
                let Meaning::Value(slot) = find(names, name) else {
                    panic!("the checker let `{name}` pass");
                };
                if slot.replaced.get() {
                    self.old_kept.set(self.old_kept.get() + 1);
                }
                if slot.written.get() > made {
                    self.new_seen.set(self.new_seen.get() + 1);
                }
                slot.value.borrow().clone()
            }
            Expr::Binary(op, a, b) => {
                let (a, b) = (
                    int(&self.eval(a, names, made)?),
                    int(&self.eval(b, names, made)?),
                );
                Value::Int(match op {
                    Op::Add => a.wrapping_add(b),
                    Op::Sub => a.wrapping_sub(b),
                    Op::Mul => a.wrapping_mul(b),
                })
            }
            Expr::Call(callee, args) => {
                let Value::Fn(closure) = self.eval(callee, names, made)? else {
                    panic!("the checker let a call pass");
                };
                let mut inner = closure.names.clone();
                for (name, value) in closure.params.iter().zip(all(args)?) {
                    let slot = Slot {
                        value: RefCell::new(value),
                        written: Cell::new(0),
                        replaced: Cell::new(false),
                        def: false,
                    };
                    inner = with(&inner, name, Meaning::Value(Rc::new(slot)));
                }
                self.eval(&closure.body, &inner, closure.made)?
            }
            Expr::Closure(params, body) => Value::Fn(Rc::new(Closure {
                params: params.iter().map(|p| p.name.clone()).collect(),
                body: body.clone(),
                names: names.clone(),
                made,
            })),
            Expr::New(name, args) => Value::Record(find_type(names, name), Rc::new(all(args)?)),
            Expr::Field(record, name) => {
                let (ty, fields) = record_of(self.eval(record, names, made)?);
                let index = ty.fields.iter().position(|f| f == name);
                fields[index.expect("the checker lets no unknown field pass")].clone()
            }
            Expr::Is(record, name) => {
                let wanted = find_type(names, name);
                let (ty, _) = record_of(self.eval(record, names, made)?);
                let mut at = Some(&ty);
                while let Some(ty) = at {
                    if Rc::ptr_eq(ty, &wanted) {
                        return Ok(Value::Int(1));
                    }
                    at = ty.parent.as_ref();
                }
                Value::Int(0)
            }
        })
    }
}

fn int(value: &Value) -> i64 {
    match value {
        Value::Int(n) => *n,
        _ => panic!("the checker let what is not a number pass"),
    }
}

fn record_of(value: Value) -> (Rc<RecordType>, Rc<Vec<Value>>) {
    match value {
        Value::Record(ty, fields) => (ty, fields),
        _ => panic!("the checker let what is not a record pass"),
    }
}

/// Writes `value` as a cell does.
fn show(value: &Value, out: &mut String) {
    match value {
        Value::Int(n) => write!(out, "{n}").expect("a string takes any text"),
        Value::Fn(_) => out.push_str("<fn>"),
        Value::Record(ty, fields) => {
            out.push_str(&ty.name);
            out.push('(');
            for (i, field) in fields.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                show(field, out);
            }
            out.push(')');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::parse;

    #[test]
    fn a_let_is_kept_and_a_def_is_not() {
        let mut evaluator = Evaluator::default();
        let phrases = parse(
            "let x = 1; def d() -> Int = 10; fn f() -> Int = x + d(); f();
             let x = 2; def d() -> Int = 20; f(); x",
        );
        assert_eq!(
            evaluator.run(&phrases.unwrap(), 1000).unwrap(),
            "11\n21\n2\n"
        );
        assert_eq!(evaluator.old_kept.get(), 1);
        assert_eq!(evaluator.new_seen.get(), 1);
    }

    #[test]
    fn a_long_evaluation_stops() {
        let mut evaluator = Evaluator::default();
        let phrases = parse("1; def f() -> Int = f(); f()").unwrap();
        assert_eq!(evaluator.run(&phrases, 100), Err(Stop::TooLong));
        assert_eq!(evaluator.run(&[Phrase::Fail], 1), Err(Stop::Failed));
    }
}
