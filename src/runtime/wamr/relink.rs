//! Writes the import and the export sections of a cell again, with the names
//! that WAMR links by.
//!
//! WAMR gives an import what the module registered under its first name exports
//! under the second. The names of a cell are those of its session, so each
//! import of an earlier cell gets the name that the runtime registered the cell
//! with, and that of the export.
//!
//! WAMR also gives a meaning to some names of exports: it calls
//! `__post_instantiate` by itself, takes `_start` for a program, and cuts a
//! memory by `__heap_base`. A cell exports what the user named, so [`exported`]
//! gives each export a name that means nothing.

use std::ffi::CString;
use std::ops::Range;

use wasmparser::{
    BinaryReader, BinaryReaderError, CompositeInnerType, RefType, TypeRef, TypeSectionReader,
    ValType,
};

/// What gives an import of an earlier cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Origin {
    /// The name that the runtime registered the cell with.
    pub module: String,
    /// The name of the export, by [`exported`].
    pub export: CString,
}

/// The name that WAMR knows the export `name` by.
pub(super) fn exported(name: &str) -> String {
    // The one that its WASI asks for, by the specification of WASI.
    if name == "memory" {
        name.to_string()
    } else {
        format!(".{name}")
    }
}

/// A module that WAMR can link.
#[derive(Debug)]
pub(super) struct Relinked {
    pub wasm: Vec<u8>,
    /// The contents of the name section, or nothing. `wasm` does not have it.
    pub names: Vec<u8>,
    /// In the order of the module.
    pub imports: Vec<Linked>,
}

/// An import of a [`Relinked`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Linked {
    /// The names in the cell.
    pub module: String,
    pub name: String,
    pub kind: Kind,
    /// `None` is what the host gives.
    pub origin: Option<Origin>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Func,
    Table,
    Memory,
    Global,
    Tag,
}

/// The function of the host whose type only this module checks, since for WAMR
/// a reference is as good as another.
const WASM_TRY: (&str, &str) = ("env", "wasm_try");

const TYPE_SECTION: u8 = 1;
const IMPORT_SECTION: u8 = 2;
const EXPORT_SECTION: u8 = 7;
const CUSTOM_SECTION: u8 = 0;

/// Gives each import of `wasm` what `origins` has for it, in the same order,
/// where `None` is what the host gives. An `Err` says what is wrong with the
/// module.
pub(super) fn relink(wasm: &[u8], origins: Vec<Option<Origin>>) -> Result<Relinked, String> {
    let invalid = |error: BinaryReaderError| error.to_string();
    let mut reader = BinaryReader::new(wasm, 0);
    // The magic number and the version, which WAMR checks.
    let mut relinked = reader.read_bytes(8).map_err(invalid)?.to_vec();
    let given = origins.len();
    let mut origins = origins.into_iter();
    let mut types = None;
    let mut names = Vec::new();
    let mut imports = Vec::new();
    while !reader.eof() {
        let start = reader.original_position();
        let id = reader.read_u8().map_err(invalid)?;
        let mut contents = reader.read_reader().map_err(invalid)?;
        match id {
            TYPE_SECTION => types = Some(contents.clone()),
            IMPORT_SECTION => {
                let declared = declared(wasm, contents).map_err(invalid)?;
                let mut section = Vec::new();
                write_u32(&mut section, declared.len());
                for import in declared {
                    // One with no value is of a wrong count, which is said
                    // below.
                    let linked = Linked {
                        module: import.module.to_string(),
                        name: import.name.to_string(),
                        kind: import.kind,
                        origin: origins.next().flatten(),
                    };
                    match &linked.origin {
                        None => {
                            if (import.module, import.name) == WASM_TRY
                                && !is_wasm_try(types.clone(), import.func).map_err(invalid)?
                            {
                                return Err(another_type(&linked));
                            }
                            write_name(&mut section, import.module.as_bytes());
                            write_name(&mut section, import.name.as_bytes());
                        }
                        Some(origin) => {
                            write_name(&mut section, origin.module.as_bytes());
                            write_name(&mut section, origin.export.as_bytes());
                        }
                    }
                    section.extend(&wasm[import.ty]);
                    imports.push(linked);
                }
                write_section(&mut relinked, IMPORT_SECTION, &section);
                continue;
            }
            EXPORT_SECTION => {
                let section = exports(wasm, contents).map_err(invalid)?;
                write_section(&mut relinked, EXPORT_SECTION, &section);
                continue;
            }
            CUSTOM_SECTION if contents.read_string().map_err(invalid)? == "name" => {
                names = wasm[contents.original_position()..contents.range().end].to_vec();
                continue;
            }
            _ => {}
        }
        relinked.extend(&wasm[start..reader.original_position()]);
    }
    if imports.len() != given {
        return Err(format!("{given} values for {} imports", imports.len()));
    }
    Ok(Relinked {
        wasm: relinked,
        names,
        imports,
    })
}

/// What to say of an import whose value is not of its type.
pub(super) fn another_type(import: &Linked) -> String {
    format!(
        "the import `{}.{}` has another type",
        import.module, import.name
    )
}

/// An import as the module declares it.
struct Declared<'a> {
    module: &'a str,
    name: &'a str,
    kind: Kind,
    /// The index of the type, if it is a function.
    func: Option<u32>,
    /// Where the bytes of the kind and of the type are.
    ty: Range<usize>,
}

/// The imports of a section. wasmparser reads them too, but it does not say
/// where the type of each is.
fn declared<'a>(
    wasm: &'a [u8],
    mut section: BinaryReader<'a>,
) -> Result<Vec<Declared<'a>>, BinaryReaderError> {
    let mut imports = Vec::new();
    let mut add = |module, name, (ty, range): (TypeRef, Range<usize>)| {
        let (kind, func) = match ty {
            TypeRef::Func(index) | TypeRef::FuncExact(index) => (Kind::Func, Some(index)),
            TypeRef::Table(_) => (Kind::Table, None),
            TypeRef::Memory(_) => (Kind::Memory, None),
            TypeRef::Global(_) => (Kind::Global, None),
            TypeRef::Tag(_) => (Kind::Tag, None),
        };
        imports.push(Declared {
            module,
            name,
            kind,
            func,
            ty: range,
        });
    };
    for _ in 0..section.read_var_u32()? {
        let module = section.read_string()?;
        let name = section.read_string()?;
        // A group of imports of one module, that WAMR does not read: with a
        // type for each, or with one for all.
        match (name, wasm.get(section.original_position())) {
            ("", Some(0x7f)) => {
                section.read_u8()?;
                for _ in 0..section.read_var_u32()? {
                    let name = section.read_string()?;
                    add(module, name, ty(&mut section)?);
                }
            }
            ("", Some(0x7e)) => {
                section.read_u8()?;
                let ty = ty(&mut section)?;
                for _ in 0..section.read_var_u32()? {
                    add(module, section.read_string()?, ty.clone());
                }
            }
            _ => add(module, name, ty(&mut section)?),
        }
    }
    Ok(imports)
}

/// Reads a type, and where it is.
fn ty(reader: &mut BinaryReader<'_>) -> Result<(TypeRef, Range<usize>), BinaryReaderError> {
    let start = reader.original_position();
    let ty = reader.read()?;
    Ok((ty, start..reader.original_position()))
}

/// Says if the type `index` is that of `env.wasm_try`.
fn is_wasm_try(
    types: Option<BinaryReader<'_>>,
    index: Option<u32>,
) -> Result<bool, BinaryReaderError> {
    let (Some(types), Some(index)) = (types, index) else {
        return Ok(false);
    };
    let mut all = Vec::new();
    for group in TypeSectionReader::new(types)? {
        all.extend(group?.into_types());
    }
    Ok(all.get(index as usize).is_some_and(|ty| {
        matches!(&ty.composite_type.inner, CompositeInnerType::Func(ty)
            if ty.params() == [ValType::FUNCREF, ValType::Ref(RefType::ANYREF)]
                && ty.results() == [ValType::I32])
    }))
}

/// The contents of an export section, with the names of [`exported`].
fn exports(wasm: &[u8], mut section: BinaryReader<'_>) -> Result<Vec<u8>, BinaryReaderError> {
    let count = section.read_var_u32()?;
    let mut exports = Vec::new();
    write_u32(&mut exports, count as usize);
    for _ in 0..count {
        write_name(&mut exports, exported(section.read_string()?).as_bytes());
        let start = section.original_position();
        // The kind and the index.
        section.read_u8()?;
        section.read_var_u32()?;
        exports.extend(&wasm[start..section.original_position()]);
    }
    Ok(exports)
}

fn write_section(out: &mut Vec<u8>, id: u8, contents: &[u8]) {
    out.push(id);
    write_name(out, contents);
}

/// Writes a list of bytes, such as a name, after its length.
fn write_name(out: &mut Vec<u8>, bytes: &[u8]) {
    write_u32(out, bytes.len());
    out.extend(bytes);
}

/// Writes a length in LEB128. One that does not fit in 32 bits is of a module
/// that WAMR refuses.
fn write_u32(out: &mut Vec<u8>, mut value: usize) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

#[cfg(test)]
mod tests {
    use super::super::Names;
    use super::*;
    use wasmparser::{Parser, Payload};

    fn origin(module: &str, export: &str) -> Origin {
        Origin {
            module: module.to_string(),
            export: CString::new(export).unwrap(),
        }
    }

    /// The names and the type of each import.
    fn imports(wasm: &[u8]) -> Vec<(String, String, TypeRef)> {
        let mut imports = Vec::new();
        for payload in Parser::new(0).parse_all(wasm) {
            if let Payload::ImportSection(section) = payload.unwrap() {
                for import in section.into_imports() {
                    let import = import.unwrap();
                    imports.push((import.module.into(), import.name.into(), import.ty));
                }
            }
        }
        imports
    }

    const KINDS: &str = r#"(module $named
        (type $t (struct))
        (type $f (func (param (ref $t))))
        (import "repl" "f" (func (type $f)))
        (import "wasi_snapshot_preview1" "proc_exit" (func (param i32)))
        (import "repl" "t" (table 1 2 (ref null $t)))
        (import "repl" "m" (memory 1 300))
        (import "repl" "g" (global (mut (ref null $t))))
        (import "repl" "e" (tag (param i32)))
        (func $run (export "run")))"#;

    #[test]
    fn only_the_names_of_the_imports_of_cells_change() {
        let wasm = wat::parse_str(KINDS).unwrap();
        // A name longer than 127 bytes, whose length takes two.
        let long = "x".repeat(200);
        let origins: Vec<Origin> = ["f", "t", "m", "g", &long]
            .iter()
            .map(|name| origin("cell", name))
            .collect();
        let mut values: Vec<Option<Origin>> = origins.iter().cloned().map(Some).collect();
        values.insert(1, None);
        let relinked = relink(&wasm, values).unwrap();
        let mut expected = imports(&wasm);
        assert_eq!(expected.len(), 6);
        for (i, origin) in [0, 2, 3, 4, 5].into_iter().zip(&origins) {
            expected[i].0.clone_from(&origin.module);
            expected[i].1 = origin.export.to_str().unwrap().to_string();
        }
        assert_eq!(imports(&relinked.wasm), expected);
        // The code comes last, and the name section is not there.
        assert!(relinked.wasm.ends_with(b"\x0a\x04\x01\x02\0\x0b"));
        let kinds: Vec<Kind> = relinked.imports.iter().map(|i| i.kind).collect();
        use Kind::{Func, Global, Memory, Table, Tag};
        assert_eq!(kinds, [Func, Func, Table, Memory, Global, Tag]);
        assert_eq!(relinked.imports[2].name, "t");
        let names = Names::read(&relinked.names);
        assert_eq!(names.module.as_deref(), Some("named"));
        assert_eq!(names.funcs[&2], "run");
    }

    #[test]
    fn a_module_with_no_import_and_no_export_is_the_same() {
        let wasm = wat::parse_str("(module (func))").unwrap();
        let relinked = relink(&wasm, Vec::new()).unwrap();
        assert_eq!(relinked.wasm, wasm);
        assert_eq!(relinked.names, []);
    }

    #[test]
    fn an_export_gets_a_name_that_means_nothing() {
        let wat = |start: &str, dotted: &str| {
            let wat = format!(
                r#"(module (memory (export "memory") 1) (func (export "{start}"))
                    (func (export "{dotted}")))"#
            );
            wat::parse_str(wat).unwrap()
        };
        let relinked = relink(&wat("_start", "._start"), Vec::new()).unwrap();
        assert_eq!(relinked.wasm, wat("._start", ".._start"));
    }

    #[test]
    fn a_group_of_imports_becomes_single_ones() {
        let head = b"\0asm\x01\0\0\0";
        // Two groups: `a` with a type for each, and `b` with one for all.
        let section = [
            &b"\x02\x01a\0\x7f\x02\x01x\x03\x7f\0\x01y\x02\0\x01"[..],
            b"\x01b\0\x7e\x03\x7e\x01\x02\x01z\x01w",
        ]
        .concat();
        let mut wasm = head.to_vec();
        wasm.extend([IMPORT_SECTION, section.len() as u8]);
        wasm.extend(section);
        let before = imports(&wasm);
        assert_eq!(before.len(), 4);
        let one = origin("one", "e");
        let values = [None, Some(one.clone()), None, Some(one)];
        let after = imports(&relink(&wasm, values.to_vec()).unwrap().wasm);
        let names: Vec<_> = after
            .iter()
            .map(|(m, n, _)| (m.as_str(), n.as_str()))
            .collect();
        assert_eq!(names, [("a", "x"), ("one", "e"), ("b", "z"), ("one", "e")]);
        for (before, after) in before.iter().zip(&after) {
            assert_eq!(before.2, after.2);
        }
    }

    #[test]
    fn wasm_try_has_one_type() {
        let relinked = |params: &str| {
            let wat = format!(
                r#"(module (import "env" "wasm_try" (func (param {params}) (result i32))))"#
            );
            relink(&wat::parse_str(wat).unwrap(), vec![None]).map(drop)
        };
        assert_eq!(relinked("funcref anyref"), Ok(()));
        assert_eq!(
            relinked("anyref anyref"),
            Err("the import `env.wasm_try` has another type".to_string())
        );
    }
}
