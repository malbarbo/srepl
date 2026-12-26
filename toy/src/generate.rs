//! Lists of phrases for the test that the language is sequential.
//!
//! A list takes its names from a few, so it takes them again often, and most
//! operands from what is already defined. Then it writes to every `var` and
//! `def` in scope once more, and ends with phrases that show every name and call
//! every function.

use std::collections::HashMap;
use std::rc::Rc;

use crate::check::{Binding, Kind, Record, Scope, Type, check};
use crate::eval::{Evaluator, Stop};
use crate::syntax::{Expr, Function, Op, Param, Phrase, TypeName};

/// The numbers of a seed, the same on every machine (splitmix64).
pub struct Random(u64);

impl Random {
    /// The numbers of `seed`.
    pub fn new(seed: u64) -> Random {
        Random(seed)
    }

    /// A number under `limit`.
    pub fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut n = self.0;
        n = (n ^ (n >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        n = (n ^ (n >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((n ^ (n >> 31)) % limit as u64) as usize
    }

    fn pick<T: Clone>(&mut self, items: &[T]) -> Option<T> {
        match items.len() {
            0 => None,
            n => items.get(self.below(n)).cloned(),
        }
    }
}

/// A list of phrases, and what it means.
pub struct List {
    /// The phrases.
    pub phrases: Vec<Phrase>,
    /// What they show, by the evaluator.
    pub output: String,
    /// How many times it read a definition whose name had been taken again.
    pub old_kept: usize,
    /// How many times it read what was written after the code that read it.
    pub new_seen: usize,
}

impl List {
    /// The list of `seed`, or none if it takes too long to run.
    pub fn new(seed: u64) -> Option<List> {
        let mut generator = Generator {
            random: Random::new(seed),
            scope: Scope::default(),
            ranks: HashMap::new(),
            taken: None,
            phrases: Vec::new(),
        };
        let length = 10 + generator.random.below(16);
        while generator.phrases.len() < length {
            generator.phrase();
        }
        generator.rewrite();
        generator.ending();
        let mut evaluator = Evaluator::default();
        match evaluator.run(&generator.phrases, 100_000) {
            Ok(output) => Some(List {
                phrases: generator.phrases,
                output,
                old_kept: evaluator.old_kept.get(),
                new_seen: evaluator.new_seen.get(),
            }),
            Err(Stop::TooLong) => None,
            Err(Stop::Failed) => unreachable!("the generator writes no `fail`"),
        }
    }

    /// The list as one input.
    pub fn whole(&self) -> String {
        input(&self.phrases)
    }

    /// The list as inputs of a few phrases, cut at random places.
    pub fn cut(&self, random: &mut Random) -> Vec<String> {
        let mut inputs = Vec::new();
        let mut rest = &self.phrases[..];
        while !rest.is_empty() {
            let (first, after) = rest.split_at(1 + random.below(rest.len().min(4)));
            inputs.push(input(first));
            rest = after;
        }
        inputs
    }
}

fn input(phrases: &[Phrase]) -> String {
    let phrases: Vec<String> = phrases.iter().map(Phrase::to_string).collect();
    phrases.join("; ")
}

const VALUES: &[&str] = &["a", "b", "c", "d", "e", "f", "g", "h"];
/// Two of them are also names of values, which they hide.
const PARAMS: &[&str] = &["a", "b", "p", "q"];
const TYPES: &[&str] = &["A", "B", "C"];
const FIELDS: &[&str] = &["u", "v", "w", "x", "y", "z"];

struct Generator {
    random: Random,
    scope: Scope,
    /// A number for each definition, by id. What a `var` or a `def` holds only
    /// names definitions of a lower rank, so no call goes on for ever.
    ranks: HashMap<u32, usize>,
    /// The name of the first `def` being written. Its body sees the `def`, and
    /// not what the name was before.
    taken: Option<String>,
    phrases: Vec<Phrase>,
}

/// What an expression has to be.
struct Wanted<'a> {
    ty: &'a Type,
    /// A subtype does not do. The type of a function is not written, so its
    /// result has to be of the very type.
    exact: bool,
    /// The names have a rank below this one.
    below: usize,
}

impl Wanted<'_> {
    fn fits(&self, ty: &Type) -> bool {
        ty == self.ty || !self.exact && ty.is_subtype(self.ty)
    }
}

type Locals = Vec<(String, Type)>;

impl Generator {
    /// Adds a phrase, or none if the names in scope do not give what it needs.
    fn phrase(&mut self) {
        let any = usize::MAX;
        let phrase = match self.random.below(20) {
            0..=2 => self.record_type(),
            3..=4 => self.value(any).map(|(name, e)| Phrase::Let(name, e)),
            5..=6 => self.value(any).map(|(name, e)| Phrase::Var(name, e)),
            7..=9 => {
                let name = self.name();
                self.signature()
                    .and_then(|ty| self.function(name, &ty, any))
                    .map(Phrase::Fn)
            }
            10..=13 => self.assignment(),
            14..=18 => self.def(),
            _ => self.value(any).map(|(_, e)| Phrase::Show(e)),
        };
        if let Some(phrase) = phrase {
            self.add(phrase);
        }
    }

    /// Adds a phrase to the list and its names to the scope.
    fn add(&mut self, phrase: Phrase) {
        let checked = match check(std::slice::from_ref(&phrase), &self.scope) {
            Ok(checked) => checked,
            Err(refusal) => panic!("the generator wrote `{phrase}`: {refusal}"),
        };
        let ranked = match &phrase {
            Phrase::Let(name, e) => Some((name, self.rank(e))),
            Phrase::Var(name, e) => Some((name, self.rank(e) + 1)),
            Phrase::Fn(f) | Phrase::Def(f) => Some((&f.name, self.rank(&f.body))),
            _ => None,
        };
        let ranked = ranked.map(|(name, rank)| (checked.scope.values[name].id, rank));
        self.scope = checked.scope;
        if let Some((id, rank)) = ranked {
            // A `def` has its rank from before its first body.
            self.ranks.entry(id).or_insert(rank);
        }
        self.phrases.push(phrase);
    }

    /// The highest rank of the names in `expr`.
    fn rank(&self, expr: &Expr) -> usize {
        let all = |exprs: &[Expr]| exprs.iter().map(|e| self.rank(e)).max().unwrap_or(0);
        match expr {
            Expr::Int(_) => 0,
            Expr::Name(name) => match self.scope.values.get(name) {
                Some(binding) => self.ranks[&binding.id],
                None => 0,
            },
            Expr::Binary(_, a, b) => self.rank(a).max(self.rank(b)),
            Expr::Call(callee, args) => self.rank(callee).max(all(args)),
            Expr::Closure(_, body) => self.rank(body),
            Expr::New(_, args) => all(args),
            Expr::Field(value, _) | Expr::Is(value, _) => self.rank(value),
        }
    }

    fn name(&mut self) -> String {
        VALUES[self.random.below(VALUES.len())].to_string()
    }

    /// The definitions in scope, in an order that does not change.
    fn bindings(&self) -> Vec<Rc<Binding>> {
        let mut bindings: Vec<_> = self.scope.values.values().cloned().collect();
        bindings.sort_by_key(|b| b.id);
        bindings
    }

    fn records(&self) -> Vec<Rc<Record>> {
        let mut records: Vec<_> = self.scope.types.values().cloned().collect();
        records.sort_by_key(|r| r.id);
        records
    }

    fn ty(&mut self, depth: usize) -> Type {
        match self.random.below(10) {
            0..=2 if depth > 0 => {
                let params = (0..self.random.below(3)).map(|_| self.ty(depth - 1));
                let params = params.collect();
                Type::Fn(params, Box::new(self.ty(depth - 1)))
            }
            3..=6 => {
                let records = self.records();
                self.random.pick(&records).map_or(Type::Int, Type::Record)
            }
            _ => Type::Int,
        }
    }

    fn signature(&mut self) -> Option<Type> {
        let params = (0..self.random.below(3)).map(|_| self.ty(1)).collect();
        Some(Type::Fn(params, Box::new(self.ty(1))))
    }

    /// `ty` as it is written, or none if another type took the name of one in
    /// it.
    fn type_name(&self, ty: &Type) -> Option<TypeName> {
        Some(match ty {
            Type::Int => TypeName::Int,
            Type::Record(record) => {
                if self.scope.types.get(&record.name) != Some(record) {
                    return None;
                }
                TypeName::Record(record.name.clone())
            }
            Type::Fn(params, result) => TypeName::Fn(
                params
                    .iter()
                    .map(|p| self.type_name(p))
                    .collect::<Option<_>>()?,
                Box::new(self.type_name(result)?),
            ),
        })
    }

    fn record_type(&mut self) -> Option<Phrase> {
        let records = self.records();
        let parent = match self.random.below(2) {
            0 => None,
            _ => self.random.pick(&records),
        };
        let inherited = parent.as_ref().map_or(0, |p| p.fields.len());
        let count = self.random.below(3);
        let mut fields = Vec::new();
        for name in FIELDS.iter().skip(inherited).take(count) {
            let ty = self.ty(1);
            fields.push(Param {
                name: name.to_string(),
                ty: self.type_name(&ty)?,
            });
        }
        Some(Phrase::Type {
            name: TYPES[self.random.below(TYPES.len())].to_string(),
            parent: parent.map(|p| p.name.clone()),
            fields,
        })
    }

    /// A name, and a value of any type for it.
    fn value(&mut self, below: usize) -> Option<(String, Expr)> {
        let ty = self.ty(2);
        let wanted = Wanted {
            ty: &ty,
            exact: false,
            below,
        };
        Some((self.name(), self.expr(&wanted, 3, &Vec::new())?))
    }

    fn function(&mut self, name: String, ty: &Type, below: usize) -> Option<Function> {
        let Type::Fn(params, result) = ty else {
            return None;
        };
        let (params, locals) = self.params(params)?;
        let wanted = Wanted {
            ty: result,
            exact: false,
            below,
        };
        Some(Function {
            name,
            params,
            result: self.type_name(result)?,
            body: Rc::new(self.expr(&wanted, 3, &locals)?),
        })
    }

    /// Names for parameters of these types.
    fn params(&mut self, types: &[Type]) -> Option<(Vec<Param>, Locals)> {
        let first = self.random.below(PARAMS.len());
        let names = PARAMS.iter().cycle().skip(first);
        let mut params = Vec::new();
        let mut locals = Vec::new();
        for (name, ty) in names.zip(types) {
            params.push(Param {
                name: name.to_string(),
                ty: self.type_name(ty)?,
            });
            locals.push((name.to_string(), ty.clone()));
        }
        Some((params, locals))
    }

    fn assignment(&mut self) -> Option<Phrase> {
        let mut vars = self.bindings();
        vars.retain(|b| b.kind == Kind::Var);
        let var = self.random.pick(&vars)?;
        self.assign(&var)
    }

    fn assign(&mut self, var: &Binding) -> Option<Phrase> {
        let wanted = Wanted {
            ty: &var.ty,
            exact: false,
            below: self.ranks[&var.id],
        };
        let value = self.expr(&wanted, 3, &Vec::new())?;
        Some(Phrase::Assign(var.name.clone(), value))
    }

    /// A `def`, which more often than not replaces another.
    fn def(&mut self) -> Option<Phrase> {
        let mut defs = self.bindings();
        defs.retain(|b| b.kind == Kind::Def);
        if self.random.below(3) > 0
            && let Some(def) = self.random.pick(&defs)
        {
            return self.replace(&def);
        }
        let name = self.name();
        if defs.iter().any(|def| def.name == name) {
            return None;
        }
        let rank = 1 + self.random.below(4);
        let ty = self.signature()?;
        self.taken = Some(name.clone());
        let function = self.function(name, &ty, rank);
        self.taken = None;
        let phrase = Phrase::Def(function?);
        // The id that `add` is about to give it.
        let checked = check(std::slice::from_ref(&phrase), &self.scope).ok()?;
        let Phrase::Def(function) = &phrase else {
            return None;
        };
        let id = checked.scope.values[&function.name].id;
        self.ranks.insert(id, rank);
        Some(phrase)
    }

    fn replace(&mut self, def: &Binding) -> Option<Phrase> {
        let rank = self.ranks[&def.id];
        let function = self.function(def.name.clone(), &def.ty, rank)?;
        Some(Phrase::Def(function))
    }

    /// Writes to each `var` and `def`, for the code that reads them to see.
    fn rewrite(&mut self) {
        for binding in self.bindings() {
            let phrase = match binding.kind {
                Kind::Var => self.assign(&binding),
                Kind::Def => self.replace(&binding),
                Kind::Let | Kind::Fn => None,
            };
            if let Some(phrase) = phrase {
                self.add(phrase);
            }
        }
    }

    /// An expression, or none if the names in scope do not give one.
    fn expr(&mut self, wanted: &Wanted<'_>, depth: usize, locals: &Locals) -> Option<Expr> {
        let names = self.names(wanted.below, locals);
        let direct: Vec<Expr> = names
            .iter()
            .filter(|(_, ty)| wanted.fits(ty))
            .map(|(name, _)| Expr::Name(name.clone()))
            .collect();
        if self.random.below(5) < 2
            && let Some(name) = self.random.pick(&direct)
        {
            return Some(name);
        }
        if depth > 0 {
            for _ in 0..2 {
                let found = match self.random.below(3) {
                    0 => self.field(wanted, &names),
                    _ => self.call(wanted, &names, depth, locals),
                };
                if found.is_some() {
                    return found;
                }
            }
        }
        match self.build(wanted, &names, depth, locals) {
            Some(expr) => Some(expr),
            None => self.random.pick(&direct),
        }
    }

    /// The names that an expression can use, and their types. A `var` and a
    /// `def` are there more than once, to be picked more often: code that reads
    /// them is what sees a later write.
    fn names(&self, below: usize, locals: &Locals) -> Locals {
        let mut names: Locals = Vec::new();
        // The innermost local is the last one.
        for (name, ty) in locals.iter().rev() {
            if names.iter().all(|(n, _)| n != name) {
                names.push((name.clone(), ty.clone()));
            }
        }
        for binding in self.bindings() {
            if self.ranks[&binding.id] < below
                && self.taken.as_ref() != Some(&binding.name)
                && names.iter().all(|(n, _)| *n != binding.name)
            {
                let weight = match binding.kind {
                    Kind::Let | Kind::Fn => 1,
                    Kind::Var | Kind::Def => 4,
                };
                let name = (binding.name.clone(), binding.ty.clone());
                names.extend(std::iter::repeat_n(name, weight));
            }
        }
        names
    }

    fn field(&mut self, wanted: &Wanted<'_>, names: &Locals) -> Option<Expr> {
        let mut fields = Vec::new();
        for (name, ty) in names {
            if let Type::Record(record) = ty {
                for (field, ty) in &record.fields {
                    if wanted.fits(ty) {
                        let record = Box::new(Expr::Name(name.clone()));
                        fields.push(Expr::Field(record, field.clone()));
                    }
                }
            }
        }
        self.random.pick(&fields)
    }

    fn call(
        &mut self,
        wanted: &Wanted<'_>,
        names: &Locals,
        depth: usize,
        locals: &Locals,
    ) -> Option<Expr> {
        let functions: Vec<_> = names
            .iter()
            .filter(|(_, ty)| matches!(ty, Type::Fn(_, result) if wanted.fits(result)))
            .cloned()
            .collect();
        let (name, ty) = self.random.pick(&functions)?;
        self.call_of(Expr::Name(name), &ty, wanted.below, depth, locals)
    }

    /// A call of `callee`, of the type `ty`.
    fn call_of(
        &mut self,
        callee: Expr,
        ty: &Type,
        below: usize,
        depth: usize,
        locals: &Locals,
    ) -> Option<Expr> {
        let Type::Fn(params, _) = ty else {
            return None;
        };
        let args = self.all(params.iter(), below, depth.saturating_sub(1), locals)?;
        Some(Expr::Call(Box::new(callee), args))
    }

    fn all<'a>(
        &mut self,
        types: impl Iterator<Item = &'a Type>,
        below: usize,
        depth: usize,
        locals: &Locals,
    ) -> Option<Vec<Expr>> {
        types
            .map(|ty| {
                let wanted = Wanted {
                    ty,
                    exact: false,
                    below,
                };
                self.expr(&wanted, depth, locals)
            })
            .collect()
    }

    /// A new value.
    fn build(
        &mut self,
        wanted: &Wanted<'_>,
        names: &Locals,
        depth: usize,
        locals: &Locals,
    ) -> Option<Expr> {
        let next = depth.saturating_sub(1);
        match wanted.ty {
            Type::Int => {
                let mut records = names.clone();
                records.retain(|(_, ty)| matches!(ty, Type::Record(_)));
                let types = self.records();
                match self.random.below(4) {
                    0 | 1 if depth > 0 => {
                        let op = [Op::Add, Op::Sub, Op::Mul][self.random.below(3)];
                        let a = self.expr(wanted, next, locals)?;
                        let b = self.expr(wanted, next, locals)?;
                        Some(Expr::Binary(op, Box::new(a), Box::new(b)))
                    }
                    2 if !records.is_empty() => {
                        let (name, _) = self.random.pick(&records)?;
                        let ty = self.random.pick(&types)?;
                        Some(Expr::Is(Box::new(Expr::Name(name)), ty.name.clone()))
                    }
                    _ => Some(Expr::Int(self.random.below(100) as i64)),
                }
            }
            Type::Record(_) => {
                let mut types = self.records();
                // A subtype can have a field of the type itself, so in the end
                // only the type itself does.
                types.retain(|r| {
                    let ty = Type::Record(r.clone());
                    wanted.fits(&ty) && (depth > 0 || ty == *wanted.ty)
                });
                let record = self.random.pick(&types)?;
                let fields = record.fields.iter().map(|(_, ty)| ty);
                let args = self.all(fields, wanted.below, next, locals)?;
                Some(Expr::New(record.name.clone(), args))
            }
            Type::Fn(params, result) => {
                let (params, inner) = self.params(params)?;
                let locals = [locals.clone(), inner].concat();
                let result = Wanted {
                    ty: result,
                    exact: true,
                    below: wanted.below,
                };
                let body = self.expr(&result, next, &locals)?;
                Some(Expr::Closure(params, Rc::new(body)))
            }
        }
    }

    /// Adds phrases that show every name in scope, and call every function.
    fn ending(&mut self) {
        for binding in self.bindings() {
            self.probe(Expr::Name(binding.name.clone()), &binding.ty, 3);
        }
    }

    fn probe(&mut self, expr: Expr, ty: &Type, depth: usize) {
        self.add(Phrase::Show(expr.clone()));
        if depth == 0 {
            return;
        }
        match ty {
            Type::Int => {}
            Type::Record(record) => {
                for (field, ty) in &record.fields {
                    // The other fields were shown with the record.
                    if matches!(ty, Type::Fn(..)) {
                        let field = Expr::Field(Box::new(expr.clone()), field.clone());
                        self.probe(field, ty, depth - 1);
                    }
                }
                for ty in self.records() {
                    let test = Expr::Is(Box::new(expr.clone()), ty.name.clone());
                    self.add(Phrase::Show(test));
                }
            }
            Type::Fn(_, result) => {
                if let Some(call) = self.call_of(expr, ty, usize::MAX, 1, &Vec::new()) {
                    self.probe(call, result, depth - 1);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::parse;

    #[test]
    fn a_seed_gives_one_list() {
        for seed in 0..20 {
            let (a, b) = (List::new(seed), List::new(seed));
            assert_eq!(a.map(|l| l.phrases), b.map(|l| l.phrases));
        }
    }

    #[test]
    fn a_list_is_read_as_it_was_written() {
        let mut lists = 0;
        for list in (0..50).filter_map(List::new) {
            lists += 1;
            assert_eq!(parse(&list.whole()).as_ref(), Ok(&list.phrases));
            let mut cut = Vec::new();
            for input in list.cut(&mut Random::new(1)) {
                cut.extend(parse(&input).unwrap());
            }
            assert_eq!(cut, list.phrases);
        }
        assert!(lists > 40, "{lists}");
    }
}
