//! The types of an input, and where each of its names is defined.

use std::collections::HashMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use crate::Refusal;
use crate::syntax::{self, Op, Param, TypeName};

/// The type of a value.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    /// A number.
    Int,
    /// A record.
    Record(Rc<Record>),
    /// A function: its parameters and its result.
    Fn(Vec<Type>, Box<Type>),
}

/// A record type. Two of them are the same if they come from the same phrase.
#[derive(Debug)]
pub struct Record {
    /// No other phrase of the session has it.
    pub id: u32,
    /// The name it was given, which another type can have taken since.
    pub name: String,
    /// The type it is a subtype of.
    pub parent: Option<Rc<Record>>,
    /// The fields of the parent, and then its own.
    pub fields: Vec<(String, Type)>,
}

impl PartialEq for Record {
    fn eq(&self, other: &Record) -> bool {
        self.id == other.id
    }
}

impl Eq for Record {}

impl Hash for Record {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl Type {
    /// Returns `true` if a value of this type can stand for one of `other`,
    /// `false` otherwise.
    pub fn is_subtype(&self, other: &Type) -> bool {
        match (self, other) {
            (Type::Record(a), Type::Record(b)) => {
                let mut at = Some(a);
                while let Some(record) = at {
                    if record == b {
                        return true;
                    }
                    at = record.parent.as_ref();
                }
                false
            }
            _ => self == other,
        }
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::Int => f.write_str("Int"),
            Type::Record(record) => f.write_str(&record.name),
            Type::Fn(params, result) => {
                let params: Vec<String> = params.iter().map(Type::to_string).collect();
                write!(f, "fn({}) -> {result}", params.join(", "))
            }
        }
    }
}

/// What defined a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `let`
    Let,
    /// `var`
    Var,
    /// `fn`
    Fn,
    /// `def`
    Def,
}

/// A definition of a name.
#[derive(Debug, PartialEq, Eq)]
pub struct Binding {
    /// No other phrase of the session has it.
    pub id: u32,
    /// The name.
    pub name: String,
    /// What defined it.
    pub kind: Kind,
    /// The type of its value.
    pub ty: Type,
}

/// The definitions that an input can name.
#[derive(Clone, Default)]
pub struct Scope {
    /// The values.
    pub values: HashMap<String, Rc<Binding>>,
    /// The record types.
    pub types: HashMap<String, Rc<Record>>,
    next_id: u32,
}

impl Scope {
    /// Takes the ids of an input that failed. A value of one of its types can
    /// be in a variable, so no other type can have the same id.
    pub fn skip_ids_of(&mut self, failed: &Scope) {
        self.next_id = failed.next_id;
    }

    fn id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }
}

/// An expression with its type.
#[derive(Debug)]
pub struct Expr {
    /// The type of its value.
    pub ty: Type,
    /// What it does.
    pub kind: ExprKind,
}

/// What an [`Expr`] does. A name became the place where its value is.
#[derive(Debug)]
pub enum ExprKind {
    /// A number.
    Int(i64),
    /// The parameter at this index.
    Param(u32),
    /// The value at this index of those that the closure keeps.
    Capture(u32),
    /// The value of a `let` or of a `var`.
    Value(Rc<Binding>),
    /// The function of a `fn` or of a `def`, as a value.
    Function(Rc<Binding>),
    /// Arithmetic.
    Binary(Op, Box<Expr>, Box<Expr>),
    /// A call of a `fn` or of a `def` by its name.
    CallNamed(Rc<Binding>, Vec<Expr>),
    /// A call of a value.
    Call(Box<Expr>, Vec<Expr>),
    /// A function that keeps values of the code around it.
    Closure {
        /// The values it keeps, as the code around it reads them.
        captures: Vec<Expr>,
        /// Its result.
        body: Box<Expr>,
    },
    /// A record.
    New(Rc<Record>, Vec<Expr>),
    /// The field at this index.
    Field(Box<Expr>, u32),
    /// A type test.
    Is(Box<Expr>, Rc<Record>),
}

/// A phrase whose names have a place.
#[derive(Debug)]
pub enum Phrase {
    /// A record type.
    Type(Rc<Record>),
    /// A `let` or a `var`.
    Value(Rc<Binding>, Expr),
    /// A `fn`, and its body.
    Fn(Rc<Binding>, Expr),
    /// A `def`, and its body. `first` is `false` if it writes to an earlier
    /// one.
    Def {
        /// The definition, which is the earlier one if there is one.
        binding: Rc<Binding>,
        /// It is the first of its name.
        first: bool,
        /// The result of the function.
        body: Expr,
    },
    /// A new value for a `var`.
    Assign(Rc<Binding>, Expr),
    /// Shows a value.
    Show(Expr),
    /// Traps.
    Fail,
}

/// An input that can be compiled.
pub struct Checked {
    /// Its phrases.
    pub phrases: Vec<Phrase>,
    /// The scope after them.
    pub scope: Scope,
    /// The values of earlier inputs that it uses.
    pub values: Vec<Rc<Binding>>,
    /// The record types of earlier inputs that it makes values of.
    pub made: Vec<Rc<Record>>,
}

/// Finds the types and the names of an input.
pub fn check(phrases: &[syntax::Phrase], scope: &Scope) -> Result<Checked, Refusal> {
    let mut checker = Checker::new(scope);
    let phrases = phrases
        .iter()
        .map(|phrase| checker.phrase(phrase))
        .collect::<Result<_, _>>()?;
    Ok(Checked {
        phrases,
        scope: checker.scope,
        values: checker.values,
        made: checker.made,
    })
}

/// The type of an expression.
pub fn type_of(expr: &syntax::Expr, scope: &Scope) -> Result<Type, Refusal> {
    Ok(Checker::new(scope).expr(expr)?.ty)
}

struct Checker {
    scope: Scope,
    /// The last id of the inputs before this one.
    before: u32,
    values: Vec<Rc<Binding>>,
    made: Vec<Rc<Record>>,
    /// The functions around the code, the outermost first.
    functions: Vec<Locals>,
}

#[derive(Default)]
struct Locals {
    params: Vec<(String, Type)>,
    captures: Vec<(String, Expr)>,
}

fn refuse<T>(message: String) -> Result<T, Refusal> {
    Err(Refusal(message))
}

fn distinct<'a>(names: impl Iterator<Item = &'a String>) -> Result<(), Refusal> {
    let mut seen = Vec::new();
    for name in names {
        if seen.contains(&name) {
            return refuse(format!("`{name}` is there twice"));
        }
        seen.push(name);
    }
    Ok(())
}

impl Checker {
    fn new(scope: &Scope) -> Checker {
        Checker {
            scope: scope.clone(),
            before: scope.next_id,
            values: Vec::new(),
            made: Vec::new(),
            functions: Vec::new(),
        }
    }

    fn bind(&mut self, name: &str, kind: Kind, ty: Type) -> Rc<Binding> {
        let binding = Rc::new(Binding {
            id: self.scope.id(),
            name: name.to_string(),
            kind,
            ty,
        });
        self.scope.values.insert(name.to_string(), binding.clone());
        binding
    }

    fn phrase(&mut self, phrase: &syntax::Phrase) -> Result<Phrase, Refusal> {
        Ok(match phrase {
            syntax::Phrase::Type {
                name,
                parent,
                fields,
            } => {
                let parent = parent.as_ref().map(|p| self.record(p)).transpose()?;
                let mut all = parent.as_ref().map_or(Vec::new(), |p| p.fields.clone());
                all.extend(self.params(fields)?);
                distinct(all.iter().map(|(name, _)| name))?;
                let record = Rc::new(Record {
                    id: self.scope.id(),
                    name: name.clone(),
                    parent,
                    fields: all,
                });
                self.scope.types.insert(name.clone(), record.clone());
                Phrase::Type(record)
            }
            syntax::Phrase::Let(name, value) => {
                let value = self.expr(value)?;
                Phrase::Value(self.bind(name, Kind::Let, value.ty.clone()), value)
            }
            syntax::Phrase::Var(name, value) => {
                let value = self.expr(value)?;
                Phrase::Value(self.bind(name, Kind::Var, value.ty.clone()), value)
            }
            syntax::Phrase::Fn(function) => {
                let ty = self.signature(function)?;
                // Before the name is taken, so the body sees the earlier one.
                let body = self.body(function)?;
                Phrase::Fn(self.bind(&function.name, Kind::Fn, ty), body)
            }
            syntax::Phrase::Assign(name, value) => {
                let binding = self.value(name)?;
                if binding.kind != Kind::Var {
                    return refuse(format!("`{name}` is not a var"));
                }
                Phrase::Assign(binding.clone(), self.expect(value, &binding.ty)?)
            }
            syntax::Phrase::Def(function) => {
                let ty = self.signature(function)?;
                let name = &function.name;
                let earlier = self.scope.values.get(name);
                let (binding, first) = match earlier.filter(|b| b.kind == Kind::Def) {
                    Some(earlier) if earlier.ty != ty => {
                        return refuse(format!("`{name}` has the type {}", earlier.ty));
                    }
                    Some(_) => (self.value(name)?, false),
                    None => (self.bind(name, Kind::Def, ty), true),
                };
                Phrase::Def {
                    binding,
                    first,
                    body: self.body(function)?,
                }
            }
            syntax::Phrase::Show(value) => Phrase::Show(self.expr(value)?),
            syntax::Phrase::Fail => Phrase::Fail,
        })
    }

    fn signature(&self, function: &syntax::Function) -> Result<Type, Refusal> {
        let params = self.params(&function.params)?;
        Ok(Type::Fn(
            params.into_iter().map(|(_, ty)| ty).collect(),
            Box::new(self.ty(&function.result)?),
        ))
    }

    fn body(&mut self, function: &syntax::Function) -> Result<Expr, Refusal> {
        let result = self.ty(&function.result)?;
        self.functions.push(Locals {
            params: self.params(&function.params)?,
            captures: Vec::new(),
        });
        let body = self.expect(&function.body, &result);
        self.functions.pop();
        body
    }

    fn params(&self, params: &[Param]) -> Result<Vec<(String, Type)>, Refusal> {
        distinct(params.iter().map(|p| &p.name))?;
        params
            .iter()
            .map(|p| Ok((p.name.clone(), self.ty(&p.ty)?)))
            .collect()
    }

    fn ty(&self, name: &TypeName) -> Result<Type, Refusal> {
        Ok(match name {
            TypeName::Int => Type::Int,
            TypeName::Record(name) => Type::Record(self.record(name)?),
            TypeName::Fn(params, result) => Type::Fn(
                params
                    .iter()
                    .map(|p| self.ty(p))
                    .collect::<Result<_, _>>()?,
                Box::new(self.ty(result)?),
            ),
        })
    }

    fn record(&self, name: &str) -> Result<Rc<Record>, Refusal> {
        match self.scope.types.get(name) {
            Some(record) => Ok(record.clone()),
            None => refuse(format!("there is no type `{name}`")),
        }
    }

    /// The definition of a name outside the functions.
    fn value(&mut self, name: &str) -> Result<Rc<Binding>, Refusal> {
        let Some(binding) = self.scope.values.get(name) else {
            return refuse(format!("there is no `{name}`"));
        };
        if binding.id <= self.before && !self.values.contains(binding) {
            self.values.push(binding.clone());
        }
        Ok(binding.clone())
    }

    /// The place of `name` for the code of `functions[..depth]`, if one of them
    /// has it.
    fn local(&mut self, name: &str, depth: usize) -> Option<Expr> {
        let index = depth.checked_sub(1)?;
        let find = |names: &[(String, Type)]| {
            let index = names.iter().position(|(n, _)| n == name)?;
            Some((index as u32, names[index].1.clone()))
        };
        let locals = &self.functions[index];
        if let Some((param, ty)) = find(&locals.params) {
            let kind = ExprKind::Param(param);
            return Some(Expr { ty, kind });
        }
        let kept = locals.captures.iter().position(|(n, _)| n == name);
        let (capture, ty) = match kept {
            Some(kept) => (kept, locals.captures[kept].1.ty.clone()),
            None => {
                let outer = self.local(name, index)?;
                let ty = outer.ty.clone();
                let captures = &mut self.functions[index].captures;
                captures.push((name.to_string(), outer));
                (captures.len() - 1, ty)
            }
        };
        let kind = ExprKind::Capture(capture as u32);
        Some(Expr { ty, kind })
    }

    /// An expression whose value stands for one of the type `ty`.
    fn expect(&mut self, expr: &syntax::Expr, ty: &Type) -> Result<Expr, Refusal> {
        let checked = self.expr(expr)?;
        if !checked.ty.is_subtype(ty) {
            return refuse(format!("`{expr}` is of type {}, not {ty}", checked.ty));
        }
        Ok(checked)
    }

    fn args(&mut self, args: &[syntax::Expr], types: &[Type]) -> Result<Vec<Expr>, Refusal> {
        if args.len() != types.len() {
            return refuse(format!("{} values for {}", args.len(), types.len()));
        }
        args.iter()
            .zip(types)
            .map(|(arg, ty)| self.expect(arg, ty))
            .collect()
    }

    fn expr(&mut self, expr: &syntax::Expr) -> Result<Expr, Refusal> {
        let (ty, kind) = match expr {
            syntax::Expr::Int(n) => (Type::Int, ExprKind::Int(*n)),
            syntax::Expr::Name(name) => {
                if let Some(local) = self.local(name, self.functions.len()) {
                    return Ok(local);
                }
                let binding = self.value(name)?;
                let ty = binding.ty.clone();
                match binding.kind {
                    Kind::Let | Kind::Var => (ty, ExprKind::Value(binding)),
                    Kind::Fn | Kind::Def => (ty, ExprKind::Function(binding)),
                }
            }
            syntax::Expr::Binary(op, a, b) => {
                let a = Box::new(self.expect(a, &Type::Int)?);
                let b = Box::new(self.expect(b, &Type::Int)?);
                (Type::Int, ExprKind::Binary(*op, a, b))
            }
            syntax::Expr::Call(callee, args) => {
                let shown = callee;
                let callee = self.expr(callee)?;
                let Type::Fn(params, result) = callee.ty.clone() else {
                    return refuse(format!("`{shown}` is not a function"));
                };
                let args = self.args(args, &params)?;
                let kind = match callee.kind {
                    ExprKind::Function(binding) => ExprKind::CallNamed(binding, args),
                    _ => ExprKind::Call(Box::new(callee), args),
                };
                (*result, kind)
            }
            syntax::Expr::Closure(params, body) => {
                let params = self.params(params)?;
                let types = params.iter().map(|(_, ty)| ty.clone()).collect();
                self.functions.push(Locals {
                    params,
                    captures: Vec::new(),
                });
                let body = self.expr(body);
                let locals = self.functions.pop().unwrap_or_default();
                let body = Box::new(body?);
                (
                    Type::Fn(types, Box::new(body.ty.clone())),
                    ExprKind::Closure {
                        captures: locals.captures.into_iter().map(|(_, e)| e).collect(),
                        body,
                    },
                )
            }
            syntax::Expr::New(name, args) => {
                let record = self.record(name)?;
                if record.id <= self.before && !self.made.contains(&record) {
                    self.made.push(record.clone());
                }
                let types: Vec<Type> = record.fields.iter().map(|(_, ty)| ty.clone()).collect();
                let args = self.args(args, &types)?;
                (Type::Record(record.clone()), ExprKind::New(record, args))
            }
            syntax::Expr::Field(value, name) => {
                let checked = self.expr(value)?;
                let field = match &checked.ty {
                    Type::Record(record) => record
                        .fields
                        .iter()
                        .position(|(field, _)| field == name)
                        .map(|index| (index, record.fields[index].1.clone())),
                    _ => None,
                };
                let Some((index, ty)) = field else {
                    return refuse(format!("`{value}` has no field `{name}`"));
                };
                (ty, ExprKind::Field(Box::new(checked), index as u32))
            }
            syntax::Expr::Is(value, name) => {
                let checked = self.expr(value)?;
                if !matches!(checked.ty, Type::Record(_)) {
                    return refuse(format!("`{value}` is not a record"));
                }
                let record = self.record(name)?;
                (Type::Int, ExprKind::Is(Box::new(checked), record))
            }
        };
        Ok(Expr { ty, kind })
    }
}
