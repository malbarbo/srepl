//! Compiles a checked input to one cell.
//!
//! - An `Int` is an `i64`. A record is a struct whose first field is the
//!   function that shows it, so that a cell shows a record of a type it does
//!   not know. A function is a struct with its code and what the code keeps.
//! - A `let` and a `var` are mutable globals that `run` writes. A `fn` is a
//!   function. A `def` is a mutable global with a function, which the calls
//!   read and another `def` writes.
//! - Each is published under its name, so the last definition is the one that
//!   later cells import. The function that shows the records of the type `A`
//!   is `A.show`, and the runtime is `rt.*`, which no name of the language can
//!   be.

use std::collections::HashMap;
use std::rc::Rc;

use srepl::session::{Cell, Published};
use wasm_encoder::{
    BlockType, CodeSection, CompositeInnerType, CompositeType, ConstExpr, ElementSection, Elements,
    EntityType, ExportKind, ExportSection, FieldType, Function, FunctionSection, GlobalSection,
    GlobalType, HeapType, ImportSection, InstructionSink, MemArg, MemorySection, MemoryType,
    Module, NameMap, NameSection, RefType, StorageType, StructType, SubType, TypeSection, ValType,
};

use crate::check::{Binding, Checked, Expr, ExprKind, Kind, Phrase, Record, Type};
use crate::syntax::Op;

/// The functions that every cell imports, at these indices.
const CHECK_INTERRUPT: u32 = 0;
const RT_INT: u32 = 1;
const RT_PUT: u32 = 2;
const RT_SHOW: u32 = 3;
const RT_LINE: u32 = 4;
const RT: [&str; 4] = ["rt.int", "rt.put", "rt.show", "rt.line"];

/// The types that every cell has, at these indices: the function that shows a
/// record, and the struct that every record is a subtype of.
const SHOW: u32 = 0;
const ROOT: u32 = 1;

/// How many times a cell counts before it asks for a Stop.
const CHECKS: i32 = 1000;

fn reference(ty: u32, nullable: bool) -> ValType {
    ValType::Ref(RefType {
        nullable,
        heap_type: HeapType::Concrete(ty),
    })
}

/// The type of a global that starts null.
fn nullable(ty: ValType) -> ValType {
    match ty {
        ValType::Ref(ty) => ValType::Ref(RefType {
            nullable: true,
            ..ty
        }),
        number => number,
    }
}

fn structure(parent: Option<u32>, is_final: bool, fields: &[ValType]) -> SubType {
    let fields = fields
        .iter()
        .map(|ty| FieldType {
            element_type: StorageType::Val(*ty),
            mutable: false,
        })
        .collect();
    composite(
        parent,
        is_final,
        CompositeInnerType::Struct(StructType { fields }),
    )
}

fn function(params: &[ValType], results: &[ValType]) -> SubType {
    let ty = wasm_encoder::FuncType::new(params.iter().copied(), results.iter().copied());
    composite(None, true, CompositeInnerType::Func(ty))
}

fn composite(supertype_idx: Option<u32>, is_final: bool, inner: CompositeInnerType) -> SubType {
    SubType {
        is_final,
        supertype_idx,
        composite_type: CompositeType {
            inner,
            shared: false,
            descriptor: None,
            describes: None,
        },
    }
}

/// The types of a cell. Equal groups of two cells are the same types.
struct Types {
    section: TypeSection,
    count: u32,
    /// Functions that are not in a group with another type.
    functions: HashMap<(Vec<ValType>, Vec<ValType>), u32>,
    records: HashMap<u32, u32>,
    /// The structs of the functions as values. The code of each is the type
    /// before it.
    closures: HashMap<Type, u32>,
}

impl Types {
    fn new() -> Types {
        let mut types = Types {
            section: TypeSection::new(),
            count: 0,
            functions: HashMap::new(),
            records: HashMap::new(),
            closures: HashMap::new(),
        };
        types.group([
            function(&[reference(ROOT, false)], &[]),
            structure(None, false, &[reference(SHOW, false)]),
        ]);
        types
    }

    /// Adds a recursive group, and returns the index of its first type.
    fn group<const N: usize>(&mut self, group: [SubType; N]) -> u32 {
        let first = self.count;
        self.section.ty().rec(group);
        self.count += N as u32;
        first
    }

    fn function(&mut self, params: &[ValType], results: &[ValType]) -> u32 {
        let key = (params.to_vec(), results.to_vec());
        if let Some(index) = self.functions.get(&key) {
            return *index;
        }
        let index = self.group([function(params, results)]);
        self.functions.insert(key, index);
        index
    }

    /// The type of the values of `ty`.
    fn value(&mut self, ty: &Type) -> ValType {
        match ty {
            Type::Int => ValType::I64,
            Type::Record(record) => reference(self.record(record), false),
            Type::Fn(..) => reference(self.closure(ty), false),
        }
    }

    /// The struct of a record. The group has a second type, which no value has
    /// and which no other record type has, since two types with the same
    /// structure would be one.
    fn record(&mut self, record: &Rc<Record>) -> u32 {
        if let Some(index) = self.records.get(&record.id) {
            return *index;
        }
        let parent = record.parent.as_ref().map_or(ROOT, |p| self.record(p));
        let mut fields = vec![reference(SHOW, false)];
        for (_, ty) in &record.fields {
            fields.push(self.value(ty));
        }
        let bits: Vec<ValType> = (0..u32::BITS)
            .map(|bit| match record.id >> bit & 1 {
                0 => ValType::I32,
                _ => ValType::I64,
            })
            .collect();
        let index = self.group([
            structure(Some(parent), false, &fields),
            structure(None, true, &bits),
        ]);
        self.records.insert(record.id, index);
        index
    }

    /// The parameters and the result of a function type.
    fn signature(&mut self, ty: &Type) -> (Vec<ValType>, ValType) {
        let Type::Fn(params, result) = ty else {
            unreachable!("the checker calls only functions");
        };
        let params = params.iter().map(|p| self.value(p)).collect();
        (params, self.value(result))
    }

    /// The type of a `fn` or a `def`, whose code keeps nothing.
    fn plain(&mut self, ty: &Type) -> u32 {
        let (params, result) = self.signature(ty);
        self.function(&params, &[result])
    }

    /// The struct of a function as a value. Its code takes the struct before
    /// the parameters.
    fn closure(&mut self, ty: &Type) -> u32 {
        if let Some(index) = self.closures.get(ty) {
            return *index;
        }
        let (mut params, result) = self.signature(ty);
        let code = self.count;
        params.insert(0, reference(code + 1, false));
        self.group([
            function(&params, &[result]),
            structure(None, false, &[reference(code, false)]),
        ]);
        self.closures.insert(ty.clone(), code + 1);
        code + 1
    }

    /// The struct of a closure that keeps `captures`.
    fn environment(&mut self, closure: u32, captures: &[ValType]) -> u32 {
        let mut fields = vec![reference(closure - 1, false)];
        fields.extend(captures);
        self.group([structure(Some(closure), true, &fields)])
    }
}

/// The function that an expression is in.
#[derive(Clone, Copy)]
enum Around {
    /// `run`, a `fn` or a `def`, whose parameters are the locals.
    Plain,
    /// A closure with an environment of this type, which is the first local.
    Closure(u32),
}

/// Writes the module of a cell.
struct Builder {
    types: Types,
    imports: ImportSection,
    /// How many functions the cell imports.
    imported: u32,
    /// The type, the name and the code of each function of the cell. A
    /// function gets its index before it gets its code.
    functions: Vec<(u32, String, Function)>,
    globals: GlobalSection,
    /// How many globals there are, with the imported ones.
    global_count: u32,
    /// The global that counts up to the next question about a Stop.
    counter: u32,
    /// The function or the global of each definition, by id.
    places: HashMap<u32, u32>,
    /// The function that shows the records of a type, by id.
    shows: HashMap<u32, u32>,
    /// The function that calls a `fn` or a `def` as a value, by type, with
    /// its environment.
    wrappers: HashMap<Type, (u32, u32)>,
    /// The function that calls a value, by its type.
    applies: HashMap<Type, u32>,
}

/// Compiles `input`. `name` is the name of the module, which the frames of a
/// trap say.
pub fn compile(input: &Checked, name: &str) -> Cell {
    let mut builder = Builder::new(input);
    let run = builder.function(&[], &[], "run");
    let mut body = Function::new([]);
    builder.check(&mut body.instructions());
    for phrase in &input.phrases {
        builder.phrase(phrase, &mut body.instructions());
    }
    body.instructions().end();
    builder.functions[run as usize].2 = body;
    builder.finish(input, name)
}

impl Builder {
    fn new(input: &Checked) -> Builder {
        let mut builder = Builder {
            types: Types::new(),
            imports: ImportSection::new(),
            imported: 0,
            functions: Vec::new(),
            globals: GlobalSection::new(),
            global_count: 0,
            counter: 0,
            places: HashMap::new(),
            shows: HashMap::new(),
            wrappers: HashMap::new(),
            applies: HashMap::new(),
        };
        let check = builder.types.function(&[], &[ValType::I32]);
        let int = builder.types.function(&[ValType::I64], &[]);
        let put = builder.types.function(&[ValType::I32], &[]);
        let line = builder.types.function(&[], &[]);
        builder.import_function("env", "check_interrupt", check);
        for (name, ty) in RT.iter().zip([int, put, SHOW, line]) {
            builder.import_function("repl", name, ty);
        }
        for record in &input.made {
            let index = builder.import_function("repl", &show_name(&record.name), SHOW);
            builder.shows.insert(record.id, index);
        }
        for binding in &input.values {
            let place = if binding.kind == Kind::Fn {
                let ty = builder.types.plain(&binding.ty);
                builder.import_function("repl", &binding.name, ty)
            } else {
                let ty = builder.global_type(binding);
                builder.imports.import("repl", &binding.name, ty);
                builder.global_count += 1;
                builder.global_count - 1
            };
            builder.places.insert(binding.id, place);
        }
        builder.counter = builder.global(GlobalType {
            val_type: ValType::I32,
            mutable: true,
            shared: false,
        });
        builder
    }

    fn import_function(&mut self, module: &str, name: &str, ty: u32) -> u32 {
        self.imports.import(module, name, EntityType::Function(ty));
        self.imported += 1;
        self.imported - 1
    }

    /// The type of the global of a `let`, a `var` or a `def`.
    fn global_type(&mut self, binding: &Binding) -> GlobalType {
        let val_type = if binding.kind == Kind::Def {
            reference(self.types.plain(&binding.ty), true)
        } else {
            nullable(self.types.value(&binding.ty))
        };
        GlobalType {
            val_type,
            mutable: true,
            shared: false,
        }
    }

    /// Adds a global that starts null, or zero, and returns its index.
    fn global(&mut self, ty: GlobalType) -> u32 {
        let zero = match ty.val_type {
            ValType::Ref(ty) => ConstExpr::ref_null(ty.heap_type),
            ValType::I64 => ConstExpr::i64_const(0),
            _ => ConstExpr::i32_const(0),
        };
        self.globals.global(ty, &zero);
        self.global_count += 1;
        self.global_count - 1
    }

    /// Adds a function with no code yet, and returns its place in `functions`.
    fn function(&mut self, params: &[ValType], results: &[ValType], name: &str) -> u32 {
        let ty = self.types.function(params, results);
        self.function_of(ty, name)
    }

    fn function_of(&mut self, ty: u32, name: &str) -> u32 {
        self.functions
            .push((ty, name.to_string(), Function::new([])));
        self.functions.len() as u32 - 1
    }

    /// Asks for a Stop once in a while.
    fn check(&self, code: &mut InstructionSink<'_>) {
        code.global_get(self.counter)
            .i32_eqz()
            .if_(BlockType::Empty)
            .i32_const(CHECKS)
            .global_set(self.counter)
            .call(CHECK_INTERRUPT)
            .if_(BlockType::Empty)
            .unreachable()
            .end()
            .end()
            .global_get(self.counter)
            .i32_const(1)
            .i32_sub()
            .global_set(self.counter);
    }

    fn phrase(&mut self, phrase: &Phrase, run: &mut InstructionSink<'_>) {
        match phrase {
            Phrase::Type(record) => {
                let show = self.show_function(record);
                self.shows.insert(record.id, show);
            }
            Phrase::Value(binding, value) => {
                self.expr(value, Around::Plain, run);
                let ty = self.global_type(binding);
                let global = self.global(ty);
                self.places.insert(binding.id, global);
                run.global_set(global);
            }
            Phrase::Fn(binding, body) => {
                let function = self.named_function(binding, body);
                self.places.insert(binding.id, function);
            }
            Phrase::Def {
                binding,
                first,
                body,
            } => {
                if *first {
                    let ty = self.global_type(binding);
                    let global = self.global(ty);
                    self.places.insert(binding.id, global);
                }
                let function = self.named_function(binding, body);
                run.ref_func(function).global_set(self.places[&binding.id]);
            }
            Phrase::Assign(binding, value) => {
                self.expr(value, Around::Plain, run);
                run.global_set(self.places[&binding.id]);
            }
            Phrase::Show(value) => {
                self.expr(value, Around::Plain, run);
                show(&value.ty, run);
                run.call(RT_LINE);
            }
            Phrase::Fail => {
                run.unreachable();
            }
        }
    }

    /// The function of a `fn` or of a `def`.
    fn named_function(&mut self, binding: &Binding, body: &Expr) -> u32 {
        let ty = self.types.plain(&binding.ty);
        let function = self.function_of(ty, &binding.name);
        self.body(function, body, Around::Plain);
        self.imported + function
    }

    fn body(&mut self, function: u32, body: &Expr, around: Around) {
        let mut code = Function::new([]);
        self.check(&mut code.instructions());
        self.expr(body, around, &mut code.instructions());
        code.instructions().end();
        self.functions[function as usize].2 = code;
    }

    /// The function that shows the records of a type.
    fn show_function(&mut self, record: &Rc<Record>) -> u32 {
        let ty = self.types.record(record);
        let mut code = Function::new([(1, reference(ty, true))]);
        let mut sink = code.instructions();
        self.check(&mut sink);
        sink.local_get(0)
            .ref_cast_non_null(HeapType::Concrete(ty))
            .local_set(1);
        text(&record.name, &mut sink);
        text("(", &mut sink);
        for (index, (_, field)) in record.fields.iter().enumerate() {
            if index > 0 {
                text(", ", &mut sink);
            }
            sink.local_get(1).struct_get(ty, index as u32 + 1);
            show(field, &mut sink);
        }
        text(")", &mut sink);
        sink.end();
        let function = self.function_of(SHOW, &show_name(&record.name));
        self.functions[function as usize].2 = code;
        self.imported + function
    }

    /// The function that calls a `fn` or a `def` of the type `ty` as a value,
    /// and its environment, which keeps the function.
    fn wrapper(&mut self, ty: &Type) -> (u32, u32) {
        if let Some(wrapper) = self.wrappers.get(ty) {
            return *wrapper;
        }
        let plain = self.types.plain(ty);
        let closure = self.types.closure(ty);
        let environment = self.types.environment(closure, &[reference(plain, false)]);
        let (params, _) = self.types.signature(ty);
        let mut code = Function::new([]);
        let mut sink = code.instructions();
        for param in 0..params.len() as u32 {
            sink.local_get(param + 1);
        }
        sink.local_get(0)
            .ref_cast_non_null(HeapType::Concrete(environment))
            .struct_get(environment, 1)
            .call_ref(plain)
            .end();
        let function = self.function_of(closure - 1, "wrapper");
        self.functions[function as usize].2 = code;
        let wrapper = (self.imported + function, environment);
        self.wrappers.insert(ty.clone(), wrapper);
        wrapper
    }

    /// The function that calls a value of the type `ty`, which it takes after
    /// the arguments. The code to call is read from the value, which has to be
    /// evaluated once.
    fn apply(&mut self, ty: &Type) -> u32 {
        if let Some(apply) = self.applies.get(ty) {
            return *apply;
        }
        let closure = self.types.closure(ty);
        let (mut params, result) = self.types.signature(ty);
        let value = params.len() as u32;
        params.push(reference(closure, false));
        let mut code = Function::new([]);
        let mut sink = code.instructions();
        sink.local_get(value);
        for param in 0..value {
            sink.local_get(param);
        }
        sink.local_get(value)
            .struct_get(closure, 0)
            .return_call_ref(closure - 1)
            .end();
        let function = self.function(&params, &[result], "apply");
        self.functions[function as usize].2 = code;
        self.applies.insert(ty.clone(), self.imported + function);
        self.imported + function
    }

    fn all(&mut self, exprs: &[Expr], around: Around, code: &mut InstructionSink<'_>) {
        for expr in exprs {
            self.expr(expr, around, code);
        }
    }

    /// Leaves the value of `expr` on the stack.
    fn expr(&mut self, expr: &Expr, around: Around, code: &mut InstructionSink<'_>) {
        match &expr.kind {
            ExprKind::Int(n) => {
                code.i64_const(*n);
            }
            ExprKind::Param(index) => {
                code.local_get(match around {
                    Around::Plain => *index,
                    Around::Closure(_) => *index + 1,
                });
            }
            ExprKind::Capture(index) => {
                let Around::Closure(environment) = around else {
                    unreachable!("only a closure keeps values");
                };
                code.local_get(0)
                    .ref_cast_non_null(HeapType::Concrete(environment))
                    .struct_get(environment, index + 1);
            }
            ExprKind::Value(binding) => {
                code.global_get(self.places[&binding.id]);
                if binding.ty != Type::Int {
                    code.ref_as_non_null();
                }
            }
            ExprKind::Function(binding) => {
                let (wrapper, environment) = self.wrapper(&binding.ty);
                code.ref_func(wrapper);
                let place = self.places[&binding.id];
                if binding.kind == Kind::Def {
                    code.global_get(place).ref_as_non_null();
                } else {
                    code.ref_func(place);
                }
                code.struct_new(environment);
            }
            ExprKind::Binary(op, a, b) => {
                self.expr(a, around, code);
                self.expr(b, around, code);
                match op {
                    Op::Add => code.i64_add(),
                    Op::Sub => code.i64_sub(),
                    Op::Mul => code.i64_mul(),
                };
            }
            ExprKind::CallNamed(binding, args) => {
                self.all(args, around, code);
                let place = self.places[&binding.id];
                if binding.kind == Kind::Def {
                    let ty = self.types.plain(&binding.ty);
                    code.global_get(place).call_ref(ty);
                } else {
                    code.call(place);
                }
            }
            ExprKind::Call(callee, args) => {
                let apply = self.apply(&callee.ty);
                self.all(args, around, code);
                self.expr(callee, around, code);
                code.call(apply);
            }
            ExprKind::Closure { captures, body } => {
                let closure = self.types.closure(&expr.ty);
                let kept: Vec<ValType> = captures.iter().map(|c| self.types.value(&c.ty)).collect();
                let environment = self.types.environment(closure, &kept);
                let function = self.function_of(closure - 1, "closure");
                self.body(function, body, Around::Closure(environment));
                code.ref_func(self.imported + function);
                self.all(captures, around, code);
                code.struct_new(environment);
            }
            ExprKind::New(record, args) => {
                let ty = self.types.record(record);
                code.ref_func(self.shows[&record.id]);
                self.all(args, around, code);
                code.struct_new(ty);
            }
            ExprKind::Field(value, index) => {
                let Type::Record(record) = &value.ty else {
                    unreachable!("the checker finds fields only in records");
                };
                let ty = self.types.record(record);
                self.expr(value, around, code);
                code.struct_get(ty, index + 1);
            }
            ExprKind::Is(value, record) => {
                let ty = self.types.record(record);
                self.expr(value, around, code);
                code.ref_test_non_null(HeapType::Concrete(ty))
                    .i64_extend_i32_u();
            }
        }
    }

    /// Puts the sections together, and publishes the last definition of each
    /// name.
    fn finish(self, input: &Checked, name: &str) -> Cell {
        let mut exports = ExportSection::new();
        let mut publishes = Vec::new();
        exports.export("run", ExportKind::Func, self.imported);
        let mut publish = |name: String, kind, index| {
            let export = format!("export {name}");
            exports.export(&export, kind, index);
            publishes.push(Published { name, export });
        };
        for phrase in &input.phrases {
            match phrase {
                Phrase::Type(record) if input.scope.types.get(&record.name) == Some(record) => {
                    let show = self.shows[&record.id];
                    publish(show_name(&record.name), ExportKind::Func, show);
                }
                Phrase::Value(binding, _)
                | Phrase::Fn(binding, _)
                | Phrase::Def {
                    binding,
                    first: true,
                    ..
                } if input.scope.values.get(&binding.name) == Some(binding) => {
                    let kind = match binding.kind {
                        Kind::Fn => ExportKind::Func,
                        _ => ExportKind::Global,
                    };
                    publish(binding.name.clone(), kind, self.places[&binding.id]);
                }
                _ => {}
            }
        }
        let count = self.imported + self.functions.len() as u32;
        // Every function can be a value, which the module has to say.
        let mut elements = ElementSection::new();
        let all: Vec<u32> = (0..count).collect();
        elements.declared(Elements::Functions(all.into()));

        let mut declared = FunctionSection::new();
        let mut code = CodeSection::new();
        let mut names = NameMap::new();
        for (index, (ty, name, body)) in self.functions.iter().enumerate() {
            declared.function(*ty);
            code.function(body);
            names.append(self.imported + index as u32, name);
        }
        let mut name_section = NameSection::new();
        name_section.module(name);
        name_section.functions(&names);
        let mut module = Module::new();
        module
            .section(&self.types.section)
            .section(&self.imports)
            .section(&declared)
            .section(&self.globals)
            .section(&exports)
            .section(&elements)
            .section(&code)
            .section(&name_section);
        Cell {
            wasm: module.finish(),
            publishes,
        }
    }
}

/// The name of the function that shows the records of the type `name`.
fn show_name(name: &str) -> String {
    format!("{name}.show")
}

/// Shows the value of the type `ty` on the stack.
fn show(ty: &Type, code: &mut InstructionSink<'_>) {
    match ty {
        Type::Int => {
            code.call(RT_INT);
        }
        Type::Record(_) => {
            code.call(RT_SHOW);
        }
        Type::Fn(..) => {
            code.drop();
            text("<fn>", code);
        }
    }
}

fn text(text: &str, code: &mut InstructionSink<'_>) {
    for byte in text.bytes() {
        code.i32_const(byte.into()).call(RT_PUT);
    }
}

/// Where the runtime keeps things in its memory: the pointer and the length of
/// what to write, how much was written, and the text of the line.
const POINTER: i32 = 0;
const LENGTH: i32 = 4;
const WRITTEN: i32 = 8;
const TEXT: i32 = 1024;
const TEXT_SIZE: i32 = 60 * 1024;

/// The first cell of a session, which writes what the others show. The text of
/// a line waits in its memory. No other cell needs one.
pub fn runtime() -> Cell {
    const I32: MemArg = MemArg {
        offset: 0,
        align: 2,
        memory_index: 0,
    };
    const BYTE: MemArg = MemArg { align: 0, ..I32 };
    // The functions, by index.
    const WRITE: u32 = 0;
    const PUT: u32 = 1;
    const FLUSH: u32 = 2;
    const LINE: u32 = 3;
    const DIGITS: u32 = 4;
    const INT: u32 = 5;
    const SHOW_ANY: u32 = 6;
    const RUN: u32 = 7;

    let mut types = Types::new();
    let write = types.function(&[ValType::I32; 4], &[ValType::I32]);
    let put = types.function(&[ValType::I32], &[]);
    let nothing = types.function(&[], &[]);
    let int = types.function(&[ValType::I64], &[]);
    let mut imports = ImportSection::new();
    imports.import(
        "wasi_snapshot_preview1",
        "fd_write",
        EntityType::Function(write),
    );

    let mut functions = FunctionSection::new();
    let mut code = CodeSection::new();
    let mut add = |ty: u32, body: &dyn Fn(&mut InstructionSink<'_>)| {
        functions.function(ty);
        let mut function = Function::new([]);
        body(&mut function.instructions());
        function.instructions().end();
        code.function(&function);
    };
    // PUT: a byte goes to the end of the text, which is written when full.
    add(put, &|f| {
        f.i32_const(0)
            .i32_load(MemArg {
                offset: LENGTH as u64,
                ..I32
            })
            .local_get(0)
            .i32_store8(MemArg {
                offset: TEXT as u64,
                ..BYTE
            })
            .i32_const(LENGTH)
            .i32_const(LENGTH)
            .i32_load(I32)
            .i32_const(1)
            .i32_add()
            .i32_store(I32)
            .i32_const(LENGTH)
            .i32_load(I32)
            .i32_const(TEXT_SIZE)
            .i32_eq()
            .if_(BlockType::Empty)
            .call(FLUSH)
            .end();
    });
    // FLUSH: writes the text, as many times as it takes.
    add(nothing, &|f| {
        f.i32_const(POINTER)
            .i32_const(TEXT)
            .i32_store(I32)
            .block(BlockType::Empty)
            .loop_(BlockType::Empty)
            .i32_const(LENGTH)
            .i32_load(I32)
            .i32_eqz()
            .br_if(1)
            .i32_const(1)
            .i32_const(POINTER)
            .i32_const(1)
            .i32_const(WRITTEN)
            .call(WRITE)
            .if_(BlockType::Empty)
            .unreachable()
            .end()
            .i32_const(POINTER)
            .i32_const(POINTER)
            .i32_load(I32)
            .i32_const(WRITTEN)
            .i32_load(I32)
            .i32_add()
            .i32_store(I32)
            .i32_const(LENGTH)
            .i32_const(LENGTH)
            .i32_load(I32)
            .i32_const(WRITTEN)
            .i32_load(I32)
            .i32_sub()
            .i32_store(I32)
            .br(0)
            .end()
            .end();
    });
    // LINE
    add(nothing, &|f| {
        f.i32_const('\n' as i32).call(PUT).call(FLUSH);
    });
    // DIGITS: of a number with no sign.
    add(int, &|f| {
        f.local_get(0)
            .i64_const(10)
            .i64_ge_u()
            .if_(BlockType::Empty)
            .local_get(0)
            .i64_const(10)
            .i64_div_u()
            .call(DIGITS)
            .end()
            .local_get(0)
            .i64_const(10)
            .i64_rem_u()
            .i32_wrap_i64()
            .i32_const('0' as i32)
            .i32_add()
            .call(PUT);
    });
    // INT
    add(int, &|f| {
        f.local_get(0)
            .i64_const(0)
            .i64_lt_s()
            .if_(BlockType::Empty)
            .i32_const('-' as i32)
            .call(PUT)
            .i64_const(0)
            .local_get(0)
            .i64_sub()
            .local_set(0)
            .end()
            .local_get(0)
            .call(DIGITS);
    });
    // SHOW_ANY: a record says how it is shown.
    add(SHOW, &|f| {
        f.local_get(0)
            .local_get(0)
            .struct_get(ROOT, 0)
            .call_ref(SHOW);
    });
    // RUN
    add(nothing, &|_| {});

    let mut memories = MemorySection::new();
    memories.memory(MemoryType {
        minimum: 1,
        maximum: None,
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    let mut exports = ExportSection::new();
    exports.export("memory", ExportKind::Memory, 0);
    exports.export("run", ExportKind::Func, RUN);
    let mut publishes = Vec::new();
    for (name, index) in RT
        .iter()
        .zip([INT, PUT, SHOW_ANY, LINE])
        .chain([(&RT_FLUSH, FLUSH)])
    {
        exports.export(name, ExportKind::Func, index);
        publishes.push(Published {
            name: name.to_string(),
            export: name.to_string(),
        });
    }
    let mut module = Module::new();
    module
        .section(&types.section)
        .section(&imports)
        .section(&functions)
        .section(&memories)
        .section(&exports)
        .section(&code);
    Cell {
        wasm: module.finish(),
        publishes,
    }
}

const RT_FLUSH: &str = "rt.flush";

/// A cell that writes the text that an input left when it was stopped.
pub fn flush() -> Cell {
    let mut types = Types::new();
    let nothing = types.function(&[], &[]);
    let mut imports = ImportSection::new();
    imports.import("repl", RT_FLUSH, EntityType::Function(nothing));
    let mut exports = ExportSection::new();
    // The import itself is what runs.
    exports.export("run", ExportKind::Func, 0);
    let mut module = Module::new();
    module
        .section(&types.section)
        .section(&imports)
        .section(&exports);
    Cell {
        wasm: module.finish(),
        publishes: Vec::new(),
    }
}
