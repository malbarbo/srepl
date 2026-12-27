//! The [`Runtime`] on the fast interpreter of WAMR, which has nothing to compile
//! before a cell starts.
//!
//! `wamr/CMakeLists.txt` says how WAMR is built, and its `wasm_export.h` and
//! `gc_export.h` describe the functions called here.
//!
//! Only the `env.check_interrupt` of a cell sees the Ctrl-C of
//! [`Wamr::stop_on_ctrl_c`]. [`Wamr::stopper`] also ends a loop that does not
//! ask.
#![expect(unsafe_code, reason = "the functions of WAMR are C functions")]

mod relink;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::fmt;
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, AsRawFd};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use wasmparser::{BinaryReader, Name, NameSectionReader};

use super::{Frame, Import, Runtime, Trap, TrapKind, Why, ctrl_c};
use relink::{Kind, Linked, Origin, Relinked, another_type, exported, relink};

/// How a [`Wamr`] is configured.
#[derive(Debug)]
pub struct Options {
    /// The bytes of stack for the code of the cells. Only the part that the
    /// calls touch takes memory. A call from a cell to another, and one of
    /// `env.wasm_try`, also take the stack of the thread.
    pub max_wasm_stack: u32,
    /// The bytes of stack for the instantiation of a cell, with its start
    /// function and its constants. A cell whose functions another one calls
    /// keeps as many bytes of address space.
    pub start_stack: u32,
    /// The WASI of the cells. Without it a cell has of WASI only `proc_exit`.
    pub wasi: Option<Wasi>,
}

/// What the cells see through WASI.
#[derive(Debug)]
pub struct Wasi {
    /// The stdin of the cells.
    pub stdin: File,
    /// The stdout of the cells.
    pub stdout: File,
    /// The stderr of the cells.
    pub stderr: File,
    /// The arguments that the cells see, with the name of the program first.
    pub args: Vec<String>,
    /// The variables of the environment that the cells see, each with its
    /// value.
    pub env: Vec<(String, String)>,
    /// The directories that the cells can open.
    pub dirs: Vec<Dir>,
}

/// A directory that the cells can open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dir {
    /// Its path.
    pub host: PathBuf,
    /// The path that the cells see.
    pub guest: String,
}

impl Default for Options {
    /// 64 MiB of stack, 64 KiB of it for an instantiation, and no WASI.
    fn default() -> Options {
        Options {
            max_wasm_stack: 64 << 20,
            start_stack: 64 << 10,
            wasi: None,
        }
    }
}

impl Options {
    /// The default ones, with [`Wasi::inherit_stdio`].
    pub fn inherit_stdio() -> io::Result<Options> {
        Ok(Options {
            wasi: Some(Wasi::inherit_stdio()?),
            ..Options::default()
        })
    }
}

impl Wasi {
    /// The stdin, the stdout and the stderr of the process, and no argument,
    /// variable or directory.
    pub fn inherit_stdio() -> io::Result<Wasi> {
        let file = |fd: &dyn AsFd| fd.as_fd().try_clone_to_owned().map(File::from);
        Ok(Wasi {
            stdin: file(&io::stdin())?,
            stdout: file(&io::stdout())?,
            stderr: file(&io::stderr())?,
            args: Vec::new(),
            env: Vec::new(),
            dirs: Vec::new(),
        })
    }
}

/// Why a [`Wamr`] did not start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartError(String);

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "WAMR did not start: {}", self.0)
    }
}

impl std::error::Error for StartError {}

/// The modules of a session, in instances of WAMR that share one heap and one
/// state of WASI, and that go together.
pub struct Wamr {
    /// Every module that WAMR has, also of a cell that failed after it could
    /// leave a function in an earlier one. The first is empty, and its instance
    /// owns what the others share.
    modules: Vec<LoadedModule>,
    session: u64,
    max_wasm_stack: u32,
    start_stack: u32,
    /// The cells have the WASI of WAMR.
    has_wasi: bool,
    /// A Stop that the cells did not see yet.
    stop: Arc<AtomicBool>,
    /// The call that a [`Wamr::stopper`] ends.
    running: Arc<Running>,
    /// The WASI of the cells uses their descriptors.
    _stdio: Option<[File; 3]>,
}

/// An instance of a [`Wamr`], good for no other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellId {
    session: u64,
    /// The index of its module.
    index: usize,
}

/// An export of an instance, good for no other [`Wamr`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Export {
    cell: CellId,
    /// The one that WAMR knows it by.
    name: CString,
}

impl Wamr {
    /// A runtime with no cells.
    pub fn new(options: Options) -> Result<Wamr, StartError> {
        static SESSIONS: AtomicU64 = AtomicU64::new(0);
        init()?;
        let mut wamr = Wamr {
            modules: Vec::new(),
            session: SESSIONS.fetch_add(1, Ordering::Relaxed),
            max_wasm_stack: options.max_wasm_stack,
            stop: Arc::new(AtomicBool::new(false)),
            running: Arc::default(),
            start_stack: options.start_stack,
            has_wasi: options.wasi.is_some(),
            _stdio: None,
        };
        let empty = Relinked {
            wasm: b"\0asm\x01\0\0\0".to_vec(),
            names: Vec::new(),
            imports: Vec::new(),
        };
        let failed = |why: Why| StartError(why.to_string());
        let (first, _) = LoadedModule::load(empty, &wamr.name(0)).map_err(failed)?;
        let module = first.module;
        wamr.modules.push(first);
        let args = InstanceArgs::new(options.start_stack).map_err(failed)?;
        let instance = match options.wasi {
            None => args.instantiate(module).map_err(StartError)?,
            Some(wasi) => {
                let texts = WasiTexts::new(&wasi)?;
                wamr._stdio = Some([wasi.stdin, wasi.stdout, wasi.stderr]);
                let stdio = wamr._stdio.as_ref().expect("the files of above");
                args.instantiate_with_wasi(module, &texts, stdio)
                    .map_err(StartError)?
            }
        };
        wamr.modules[0].instance = Some(instance);
        Ok(wamr)
    }

    /// From now on a Ctrl-C stops the code of this runtime, and of no other,
    /// and does not end the process. Only code that calls `env.check_interrupt`
    /// sees it.
    pub fn stop_on_ctrl_c(&self) {
        ctrl_c::interrupts(ctrl_c::Target::Flag(self.stop.clone()));
    }

    /// A function that stops the code of this runtime, from any thread: that of
    /// a call, also in a loop that does not call `env.check_interrupt`, and what
    /// would run until the next [`Runtime::start`]. A cell can catch an
    /// exception at the moment that a stop comes, so call it again until the
    /// code ends. A start function ends only if it asks, and a function of the
    /// host returns first.
    pub fn stopper(&self) -> impl Fn() + Send + Sync + 'static {
        let (stop, running) = (self.stop.clone(), self.running.clone());
        move || {
            stop.store(true, Ordering::Relaxed);
            running.strike();
        }
    }

    /// What a Ctrl-C does.
    #[cfg(test)]
    pub(crate) fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// The name of the module `number` of this runtime, which no other of the
    /// process has. WAMR finds a module by it.
    fn name(&self, number: usize) -> String {
        format!("srepl-{}-{number}", self.session)
    }

    /// The module of a cell of this runtime.
    fn cell(&self, id: CellId) -> &LoadedModule {
        assert_eq!(id.session, self.session, "an instance of another runtime");
        &self.modules[id.index]
    }

    /// Runs `f`, which runs code of the cells: what it returns, and what the
    /// functions of the host kept.
    fn running<T>(&self, f: impl FnOnce() -> T) -> (T, State) {
        STATE.set(Some(State {
            stop: self.stop.clone(),
            running: self.running.clone(),
            interrupted: false,
            exit: None,
            calls: Vec::new(),
            settled: false,
        }));
        let result = f();
        let state = STATE.take().expect("the state of this call");
        (result, state)
    }

    /// A Stop that came before the code of a cell starts.
    fn stopped_before(&self) -> Result<(), Why> {
        if !self.stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        Err(interrupt())
    }

    /// How the code that `exception` stopped ended.
    fn stopped(&self, exception: String, state: State) -> Why {
        if let Some(code) = state.exit {
            return Why::Exit(code);
        }
        let kind = match kind(&exception) {
            // A cell stops itself with `unreachable` when the user asks for a
            // Stop.
            TrapKind::Unreachable if state.interrupted => TrapKind::Interrupt,
            kind => kind,
        };
        Why::Trap(Trap {
            kind,
            message: exception,
            frames: self.frames(&state.calls),
        })
    }

    fn frames(&self, calls: &[Call]) -> Vec<Frame> {
        let modules: HashMap<*mut Module, &LoadedModule> =
            self.modules.iter().map(|m| (m.module, m)).collect();
        let mut names = HashMap::new();
        calls
            .iter()
            .filter_map(|call| {
                let module = modules.get(&call.module)?;
                let names = names
                    .entry(call.module)
                    .or_insert_with(|| Names::read(&module.names));
                Some(Frame {
                    module: names.module.clone(),
                    func: names.funcs.get(&call.func).cloned(),
                    index: Some(call.func),
                    // The interpreter runs a code of its own.
                    offset: None,
                })
            })
            .collect()
    }
}

impl Drop for Wamr {
    fn drop(&mut self) {
        if let Some(first) = self.modules.first().and_then(|module| module.instance) {
            // SAFETY: the instance is alive, and no code of it runs. The others
            // go with it, and no one uses them after. The modules go later.
            unsafe { wasm_runtime_deinstantiate(first) };
        }
        // WAMR looks for a module from the last one that it registered.
        while self.modules.pop().is_some() {}
    }
}

impl Runtime for Wamr {
    type Instance = CellId;
    type Export = Export;

    fn start(&mut self) {
        self.stop.store(false, Ordering::Relaxed);
    }

    fn instantiate(&mut self, wasm: &[u8], imports: &[Import<'_, Export>]) -> Result<CellId, Why> {
        let origins = imports
            .iter()
            .map(|import| match import {
                Import::Host => None,
                Import::Export(export) => {
                    self.cell(export.cell);
                    Some(Origin {
                        module: self.name(export.cell.index),
                        export: export.name.clone(),
                    })
                }
            })
            .collect();
        let relinked = relink(wasm, origins).map_err(Why::Broken)?;
        host_has(&relinked.imports, self.has_wasi)?;
        let index = self.modules.len();
        let (loaded, links) = LoadedModule::load(relinked, &self.name(index))?;
        let module = loaded.module;
        check_funcs(module, &links)?;
        let args = InstanceArgs::new(self.start_stack)?;
        let first = self.modules[0].instance.expect("the runtime started");
        // SAFETY: the arguments and the instance are alive.
        if !unsafe { wasm_runtime_instantiation_args_set_linked_inst(args.0, first) } {
            return Err(Why::Broken("WAMR does not link to this session".into()));
        }
        self.stopped_before()?;
        // From here on the module stays, also if it fails.
        self.modules.push(loaded);
        let (result, state) = self.running(|| args.instantiate(module));
        let instance = result.map_err(|error| match Failure::of(&error, &links) {
            Failure::Ran(exception) => self.stopped(exception, state),
            Failure::NoMemory(message) => Why::Full(message),
            Failure::NotLinked(message) => Why::Broken(message),
        })?;
        self.modules[index].instance = Some(instance);
        Ok(CellId {
            session: self.session,
            index,
        })
    }

    fn export(&mut self, instance: &CellId, name: &str) -> Option<Export> {
        let module = self.cell(*instance).module;
        // For WAMR a name ends at a 0, so it has no export with one.
        let name = CString::new(exported(name)).ok()?;
        // SAFETY: the module is loaded, the indices are of its exports, and the
        // name of each is a text that lives as long as the module.
        let found = unsafe {
            (0..wasm_runtime_get_export_count(module)).any(|index| {
                let mut export = ExportType::default();
                wasm_runtime_get_export_type(module, index, &mut export);
                CStr::from_ptr(export.name) == name.as_c_str()
            })
        };
        found.then_some(Export {
            cell: *instance,
            name,
        })
    }

    fn call(&mut self, func: &Export) -> Result<(), Why> {
        let instance = self.cell(func.cell).instance.expect("a cell that started");
        // SAFETY: the instance is alive, and the name ends in a 0.
        let function = unsafe { wasm_runtime_lookup_function(instance, func.name.as_ptr()) };
        if function.is_null() {
            return Err(Why::Broken("a call of what is not a function".to_string()));
        }
        // SAFETY: the function is of the instance, which is alive.
        let (params, results) = unsafe {
            (
                wasm_func_get_param_count(function, instance),
                wasm_func_get_result_count(function, instance),
            )
        };
        if (params, results) != (0, 0) {
            return Err(Why::Broken(format!(
                "a call with no values of a function with {params} parameters and {results} results"
            )));
        }
        self.stopped_before()?;
        let env = Env::new(instance, self.max_wasm_stack)?;
        self.running.begin(&env);
        // SAFETY: the function is of the instance of `env`, and takes and gives
        // nothing.
        let (returned, state) =
            self.running(|| unsafe { wasm_runtime_call_wasm(env.0, function, 0, null_mut()) });
        // Before `env` goes.
        let struck = self.running.end();
        let exception = exception(instance);
        // Or the next call into this instance ends with it.
        // SAFETY: the instance is alive.
        unsafe { wasm_runtime_clear_exception(instance) };
        // The code that a stop ended can return as if it had not failed.
        if struck && state.exit.is_none() {
            return Err(interrupt());
        }
        if returned {
            return Ok(());
        }
        let exception = exception.unwrap_or_else(|| "unknown exception".to_string());
        Err(self.stopped(exception, state))
    }
}

/// The end of code that a Stop did not let finish.
fn interrupt() -> Why {
    Why::Trap(Trap {
        kind: TrapKind::Interrupt,
        message: "interrupt".to_string(),
        frames: Vec::new(),
    })
}

/// The call that runs, for the thread that stops it. The thread of the cells
/// takes the lock only before and after a call, and never in a function that the
/// call calls, since the stop waits for locks of WAMR with this one taken.
#[derive(Default)]
struct Running {
    env: Mutex<Option<RunningEnv>>,
    /// A stop came to this call.
    struck: AtomicBool,
}

/// The `ExecEnv` of a call.
struct RunningEnv(*mut ExecEnv);

// SAFETY: another thread only gives it to `wasm_cluster_set_exception`, which
// takes the locks of WAMR for that.
unsafe impl Send for RunningEnv {}

impl Running {
    fn begin(&self, env: &Env) {
        self.struck.store(false, Ordering::Relaxed);
        *self.env.lock().unwrap_or_else(PoisonError::into_inner) = Some(RunningEnv(env.0));
    }

    /// Ends what [`Running::begin`] began, and says if a stop came.
    fn end(&self) -> bool {
        *self.env.lock().unwrap_or_else(PoisonError::into_inner) = None;
        self.struck.load(Ordering::Relaxed)
    }

    /// Stops the call, if there is one.
    fn strike(&self) {
        let env = self.env.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(env) = &*env {
            // First, as `env.wasm_try` looks at it after it clears an exception.
            self.struck.store(true, Ordering::SeqCst);
            // SAFETY: the `ExecEnv` is alive until `end`, which waits for the
            // lock.
            unsafe { wasm_cluster_set_exception(env.0, STRUCK.as_ptr()) };
        }
    }
}

/// The exception of a stop.
const STRUCK: &CStr = c"stopped";

/// What the functions of the host know of the code that runs.
struct State {
    stop: Arc<AtomicBool>,
    running: Arc<Running>,
    /// A cell was told of a Stop.
    interrupted: bool,
    /// The code that a cell gave to `proc_exit`.
    exit: Option<i32>,
    /// The calls that were running when one last failed, innermost first.
    calls: Vec<Call>,
    /// `calls` are of a trap, which ends all the code, so the calls that fail
    /// after it have less to tell.
    settled: bool,
}

/// A call that was running, by the module and the index of its function.
struct Call {
    module: *mut Module,
    func: u32,
}

thread_local! {
    /// The state of the code that runs on this thread. WAMR runs a start
    /// function in an `ExecEnv` of its own, which could not say whose it is.
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Calls `f` with the state of the code that runs. Only what that code calls
/// calls this one, so there is a state.
fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    STATE.with_borrow_mut(|state| f(state.as_mut().expect("code that runs")))
}

/// Starts WAMR, once for the process.
fn init() -> Result<(), StartError> {
    static INIT: OnceLock<bool> = OnceLock::new();
    let started = *INIT.get_or_init(|| {
        // SAFETY: no other function of WAMR runs before these end. The log goes
        // to stdout, with the output of the cells.
        unsafe {
            if !wasm_runtime_init() {
                return false;
            }
            wasm_runtime_set_log_level(LOG_LEVEL_FATAL);
        }
        // The last one registered is the one that WAMR finds first, so
        // `proc_exit` takes the place of that of its WASI.
        register(
            c"env",
            c"check_interrupt",
            c"()i",
            check_interrupt as *mut c_void,
        ) && register(c"env", c"wasm_try", c"(rr)i", wasm_try as *mut c_void)
            && register(
                c"wasi_snapshot_preview1",
                c"proc_exit",
                c"(i)",
                proc_exit as *mut c_void,
            )
    });
    if started {
        Ok(())
    } else {
        Err(StartError("no memory".to_string()))
    }
}

/// Makes WAMR, which has started, give `function` for an import. A signature has
/// a letter for each type, where `i` is an `i32` and `r` a reference. WAMR keeps
/// the symbol, so it is leaked.
fn register(
    module: &'static CStr,
    name: &'static CStr,
    signature: &'static CStr,
    function: *mut c_void,
) -> bool {
    let symbol = Box::leak(Box::new(NativeSymbol {
        symbol: name.as_ptr(),
        function,
        signature: signature.as_ptr(),
        attachment: null_mut(),
    }));
    // SAFETY: there is one symbol, whose signature is that of its function, and
    // it lives for as long as the process.
    unsafe { wasm_runtime_register_natives(module.as_ptr(), symbol, 1) }
}

/// The functions of the host that are not of the WASI of WAMR.
const OF_SREPL: [(&str, &str); 3] = [
    ("env", "check_interrupt"),
    ("env", "wasm_try"),
    ("wasi_snapshot_preview1", "proc_exit"),
];

/// Refuses an import that the host was asked for and does not have. WAMR would
/// run the cell until it called it.
fn host_has(imports: &[Linked], has_wasi: bool) -> Result<(), Why> {
    for import in imports.iter().filter(|import| import.origin.is_none()) {
        let of_srepl = (import.module.as_str(), import.name.as_str());
        let has = import.kind == Kind::Func
            && (has_wasi || OF_SREPL.contains(&of_srepl))
            // WAMR gives `f` for `_f` too.
            && !import.name.starts_with('_')
            && match (
                CString::new(import.module.as_str()),
                CString::new(import.name.as_str()),
            ) {
                // SAFETY: WAMR has started, and only reads the names.
                (Ok(module), Ok(name)) => unsafe {
                    wasm_runtime_is_import_func_linked(module.as_ptr(), name.as_ptr())
                },
                _ => false,
            };
        if !has {
            return Err(Why::NoImport {
                module: import.module.clone(),
                name: import.name.clone(),
            });
        }
    }
    Ok(())
}

/// Refuses a function whose value has another type. WAMR refuses the other
/// kinds in the instantiation, and of a function only says it here.
fn check_funcs(module: *mut Module, imports: &[Linked]) -> Result<(), Why> {
    let mut funcs = imports.iter().filter(|import| import.kind == Kind::Func);
    // SAFETY: the module is loaded, and the indices are of its imports.
    let count = unsafe { wasm_runtime_get_import_count(module) };
    for index in 0..count {
        let mut import = ImportType::default();
        // SAFETY: as above.
        unsafe { wasm_runtime_get_import_type(module, index, &mut import) };
        if import.kind != KIND_FUNC {
            continue;
        }
        // WAMR has the imports by kind, and those of a kind in the order of the
        // module.
        let func = funcs.next().expect("a function that the module declares");
        if !import.linked {
            return Err(Why::Broken(another_type(func)));
        }
    }
    Ok(())
}

/// A module that WAMR loaded, with the bytes, which WAMR writes to and reads
/// for as long as it has the module.
struct LoadedModule {
    module: *mut Module,
    /// `None` if it failed, or did not start yet.
    instance: Option<*mut Instance>,
    _bytes: Vec<u8>,
    /// The contents of the name section, or nothing.
    names: Vec<u8>,
}

impl LoadedModule {
    /// Loads a module and registers it as `name`. Gives back its imports.
    fn load(relinked: Relinked, name: &str) -> Result<(LoadedModule, Vec<Linked>), Why> {
        let mut bytes = relinked.wasm;
        let mut error = ErrorText::new();
        let size =
            u32::try_from(bytes.len()).map_err(|_| Why::Broken("the cell is too large".into()))?;
        // SAFETY: `bytes` and `error` have the sizes given, and `bytes` lives in
        // the module until it is unloaded.
        let module = unsafe {
            wasm_runtime_load(
                bytes.as_mut_ptr(),
                size,
                error.as_mut_ptr(),
                ErrorText::SIZE,
            )
        };
        let failed = |error: &ErrorText| match Failure::of(&error.text(), &relinked.imports) {
            Failure::Ran(message) | Failure::NotLinked(message) => Why::Broken(message),
            Failure::NoMemory(message) => Why::Full(message),
        };
        if module.is_null() {
            return Err(failed(&error));
        }
        let name = CString::new(name).expect("a name with no 0");
        // SAFETY: the module is loaded, and WAMR copies the name.
        if !unsafe {
            wasm_runtime_register_module(name.as_ptr(), module, error.as_mut_ptr(), ErrorText::SIZE)
        } {
            // WAMR unloads only what is registered, and here it had no memory
            // for that.
            return Err(failed(&error));
        }
        let loaded = LoadedModule {
            module,
            instance: None,
            _bytes: bytes,
            names: relinked.names,
        };
        Ok((loaded, relinked.imports))
    }
}

impl Drop for LoadedModule {
    fn drop(&mut self) {
        // SAFETY: the module is registered, and its instance, if there was one,
        // went before.
        unsafe { wasm_runtime_unload_registered_module(self.module) };
    }
}

/// The texts of a [`Wasi`], as WAMR takes them.
struct WasiTexts {
    args: Vec<CString>,
    env: Vec<CString>,
    dirs: Vec<CString>,
}

impl WasiTexts {
    fn new(wasi: &Wasi) -> Result<WasiTexts, StartError> {
        let text = |text: String| CString::new(text).map_err(|e| StartError(e.to_string()));
        let env = wasi
            .env
            .iter()
            .map(|(name, value)| format!("{name}={value}"));
        let dirs = wasi.dirs.iter().map(|dir| {
            // WAMR takes the two paths in one text, and cuts it at the first
            // `::`.
            dir.host
                .to_str()
                .map(|host| format!("{}::{host}", dir.guest))
                .filter(|dirs| dirs.find("::") == Some(dir.guest.len()))
                .ok_or_else(|| StartError(format!("WAMR can not name {dir:?}")))
                .and_then(text)
        });
        Ok(WasiTexts {
            args: wasi
                .args
                .iter()
                .cloned()
                .map(text)
                .collect::<Result<_, _>>()?,
            env: env.map(text).collect::<Result<_, _>>()?,
            dirs: dirs.collect::<Result<_, _>>()?,
        })
    }
}

/// The arguments of an instantiation.
struct InstanceArgs(*mut InstantiationArgs);

impl InstanceArgs {
    /// The ones of an instantiation with `stack` bytes of stack.
    fn new(stack: u32) -> Result<InstanceArgs, Why> {
        let mut args = null_mut();
        // SAFETY: WAMR writes `args` if it returns `true`.
        if !unsafe { wasm_runtime_instantiation_args_create(&mut args) } {
            return Err(Why::Full("no memory for the arguments".to_string()));
        }
        // SAFETY: the arguments are alive.
        unsafe { wasm_runtime_instantiation_args_set_default_stack_size(args, stack) };
        Ok(InstanceArgs(args))
    }

    /// Makes an instance of `module`, whose cells see `texts` and `stdio`. An
    /// `Err` is the text of WAMR.
    fn instantiate_with_wasi(
        &self,
        module: *mut Module,
        texts: &WasiTexts,
        stdio: &[File; 3],
    ) -> Result<*mut Instance, String> {
        let pointers = |texts: &[CString]| -> Vec<*const c_char> {
            texts.iter().map(|t| t.as_ptr()).collect()
        };
        let [mut args, mut env, mut dirs] =
            [&texts.args, &texts.env, &texts.dirs].map(|texts| pointers(texts));
        let [stdin, stdout, stderr] = stdio.each_ref().map(|file| file.as_raw_fd().into());
        // SAFETY: the arguments are alive, and each list has the length given.
        // WAMR only reads the texts, and only in the instantiation.
        unsafe {
            let p = self.0;
            wasm_runtime_instantiation_args_set_wasi_arg(
                p,
                args.as_mut_ptr().cast(),
                args.len() as i32,
            );
            wasm_runtime_instantiation_args_set_wasi_env(p, env.as_mut_ptr(), env.len() as u32);
            wasm_runtime_instantiation_args_set_wasi_dir(
                p,
                null_mut(),
                0,
                dirs.as_mut_ptr(),
                dirs.len() as u32,
            );
            wasm_runtime_instantiation_args_set_wasi_stdio(p, stdin, stdout, stderr);
        }
        self.instantiate(module)
    }

    /// Makes an instance of `module`. An `Err` is the text of WAMR.
    fn instantiate(&self, module: *mut Module) -> Result<*mut Instance, String> {
        let mut error = ErrorText::new();
        // SAFETY: the module is loaded, the arguments are alive, and `error` has
        // the size given.
        let instance = unsafe {
            wasm_runtime_instantiate_ex2(module, self.0, error.as_mut_ptr(), ErrorText::SIZE)
        };
        if instance.is_null() {
            Err(error.text())
        } else {
            Ok(instance)
        }
    }
}

impl Drop for InstanceArgs {
    fn drop(&mut self) {
        // SAFETY: the arguments are alive.
        unsafe { wasm_runtime_instantiation_args_destroy(self.0) };
    }
}

/// The stack of a call.
struct Env(*mut ExecEnv);

impl Env {
    fn new(instance: *mut Instance, stack: u32) -> Result<Env, Why> {
        // SAFETY: the instance is alive.
        let env = unsafe { wasm_runtime_create_exec_env(instance, stack) };
        if env.is_null() {
            return Err(Why::Full("no memory for the stack".to_string()));
        }
        Ok(Env(env))
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        // SAFETY: the `ExecEnv` is alive, and no call runs on it.
        unsafe { wasm_runtime_destroy_exec_env(self.0) };
    }
}

/// The text of an error of WAMR.
struct ErrorText([u8; ErrorText::SIZE as usize]);

impl ErrorText {
    /// The one of an exception is half as long, and WAMR writes it whole.
    const SIZE: u32 = 256;

    fn new() -> ErrorText {
        ErrorText([0; ErrorText::SIZE as usize])
    }

    fn as_mut_ptr(&mut self) -> *mut c_char {
        self.0.as_mut_ptr().cast()
    }

    fn text(&self) -> String {
        let text = CStr::from_bytes_until_nul(&self.0).expect("WAMR ends a text with a 0");
        text.to_string_lossy().into_owned()
    }
}

/// What WAMR writes before the text of an exception.
const EXCEPTION: &str = "Exception: ";

/// The text of the exception of `instance`, if it has one.
fn exception(instance: *mut Instance) -> Option<String> {
    let mut error = ErrorText::new();
    // SAFETY: the instance is alive, and the text of an exception fits.
    unsafe { wasm_runtime_copy_exception(instance, error.as_mut_ptr()) }.then(|| {
        let text = error.text();
        text.strip_prefix(EXCEPTION).unwrap_or(&text).to_string()
    })
}

/// Why a module was not loaded or instantiated, of which WAMR says only a text.
#[derive(Debug, PartialEq, Eq)]
enum Failure {
    /// Its code stopped, or what comes before it: a segment, or the initializer
    /// of a global.
    Ran(String),
    NoMemory(String),
    NotLinked(String),
}

impl Failure {
    fn of(error: &str, imports: &[Linked]) -> Failure {
        if let Some((_, exception)) = error.split_once(EXCEPTION) {
            return Failure::Ran(exception.to_string());
        }
        let text = error
            .split_once(" failed: ")
            .map_or(error, |(_, text)| text);
        if let Some(what) = text.strip_prefix("failed to link import ") {
            // The names of WAMR, which cuts a long one.
            let import = imports.iter().find(|import| {
                import.origin.as_ref().is_some_and(|origin| {
                    let kind = match import.kind {
                        Kind::Func => "function",
                        Kind::Table => "table",
                        Kind::Memory => "memory",
                        Kind::Global => "global",
                        Kind::Tag => "tag",
                    };
                    let export = origin.export.to_string_lossy();
                    format!("{kind} ({}, {export})", origin.module).starts_with(what)
                })
            });
            return Failure::NotLinked(import.map_or_else(|| error.to_string(), another_type));
        }
        match text {
            "allocate memory failed"
            | "allocate linear memory failed"
            | "failed to allocate bitmaps"
            | "too many linked functions" => Failure::NoMemory(text.to_string()),
            _ if kind(text) != TrapKind::Other => Failure::Ran(text.to_string()),
            _ => Failure::NotLinked(error.to_string()),
        }
    }
}

/// What stopped the code, of which WAMR says only a text.
fn kind(exception: &str) -> TrapKind {
    match exception {
        "wasm operand stack overflow" | "native stack overflow" => TrapKind::StackOverflow,
        "out of bounds memory access" => TrapKind::MemoryOutOfBounds,
        "integer divide by zero" => TrapKind::IntegerDivisionByZero,
        "integer overflow" => TrapKind::IntegerOverflow,
        "indirect call type mismatch" => TrapKind::BadSignature,
        "uninitialized element" => TrapKind::IndirectCallToNull,
        "undefined element" | "out of bounds table access" => TrapKind::TableOutOfBounds,
        "unreachable" => TrapKind::Unreachable,
        UNCAUGHT => TrapKind::UncaughtException,
        "out of memory" | "allocate memory failed" => TrapKind::FullHeap,
        // Such as "create struct object failed".
        _ if exception.starts_with("create ") && exception.ends_with(" failed") => {
            TrapKind::FullHeap
        }
        _ => TrapKind::Other,
    }
}

/// The names of a module and of its functions, by their index.
#[derive(Default)]
struct Names {
    module: Option<String>,
    funcs: HashMap<u32, String>,
}

impl Names {
    /// Reads the contents of a name section. One that is not valid gives the
    /// names before the error, as the section is not part of the program.
    fn read(section: &[u8]) -> Names {
        let mut names = Names::default();
        for part in NameSectionReader::new(BinaryReader::new(section, 0)).map_while(Result::ok) {
            match part {
                Name::Module { name, .. } => names.module = Some(name.to_string()),
                Name::Function(funcs) => {
                    for func in funcs.into_iter().map_while(Result::ok) {
                        names.funcs.insert(func.index, func.name.to_string());
                    }
                }
                _ => {}
            }
        }
        names
    }
}

/// `env.check_interrupt`: 1 if the user asked for a Stop.
extern "C" fn check_interrupt(_: *mut ExecEnv) -> i32 {
    with_state(|state| {
        state.interrupted |= state.stop.load(Ordering::Relaxed);
        state.interrupted.into()
    })
}

/// `proc_exit`: keeps the code, and ends the cell with an exception that no
/// `catch` of it sees.
extern "C" fn proc_exit(env: *mut ExecEnv, code: i32) {
    with_state(|state| state.exit = Some(code));
    // SAFETY: WAMR gives the `ExecEnv` of the call, whose instance is alive.
    unsafe { wasm_runtime_set_exception(wasm_runtime_get_module_inst(env), c"exit".as_ptr()) };
}

/// `env.wasm_try`: calls `f` with `x`, and answers 0, or 1 when a stack overflow
/// ended the call. Any other exception stays, and ends the call of the cell too.
extern "C" fn wasm_try(env: *mut ExecEnv, f: *mut c_void, x: *mut c_void) -> i32 {
    // SAFETY: WAMR gives the `ExecEnv` of the call, whose instance is alive, and
    // keeps `f` and `x` alive as parameters of the call.
    unsafe {
        let instance = wasm_runtime_get_module_inst(env);
        if f.is_null() {
            wasm_runtime_set_exception(instance, c"null function reference".as_ptr());
            return 0;
        }
        let ty = wasm_func_obj_get_func_type(f);
        if (
            wasm_func_type_get_param_count(ty),
            wasm_func_type_get_result_count(ty),
        ) != (1, 0)
            || wasm_func_type_get_param_type(ty, 0).value_type != TYPE_ANYREF
        {
            let message = c"env.wasm_try of a function that is not [anyref] -> []";
            wasm_runtime_set_exception(instance, message.as_ptr());
            return 0;
        }
        // A reference takes two cells of the stack.
        let x = x as u64;
        let mut cells = [x as u32, (x >> 32) as u32];
        if wasm_runtime_call_func_ref(env, f, cells.len() as u32, cells.as_mut_ptr()) {
            return 0;
        }
        let exception = exception(instance).unwrap_or_default();
        if kind(&exception) == TrapKind::StackOverflow {
            // By the `ExecEnv`. `wasm_runtime_clear_exception` looks for one of
            // the instance, and can find the one that WAMR keeps for the calls
            // from other instances. This one would then end at its next jump.
            wasm_cluster_set_exception(env, null());
            if with_state(|state| state.running.struck.load(Ordering::SeqCst)) {
                // The stop came with the overflow, and was cleared too.
                wasm_cluster_set_exception(env, STRUCK.as_ptr());
                return 0;
            }
            return 1;
        }
        // The cell can still catch an exception that it threw.
        with_state(|state| state.settled = exception != UNCAUGHT);
        0
    }
}

/// The exception of a `throw` that nothing caught yet.
const UNCAUGHT: &str = "uncaught wasm exception";

/// The interpreter calls this function when a call from the host ends with an
/// exception, with the frames still there. `false` says that there is nothing
/// for WAMR to print.
#[unsafe(no_mangle)]
extern "C" fn srepl_wamr_record_calls(env: *mut ExecEnv) -> bool {
    with_state(|state| {
        if state.settled {
            return;
        }
        let mut frames = vec![CallFrame::default(); MAX_FRAMES];
        let mut error = ErrorText::new();
        // SAFETY: WAMR gives the `ExecEnv` of the call that failed, and the
        // buffers have the sizes given. The instance of a frame is alive.
        unsafe {
            let count = wasm_copy_callstack(
                env,
                frames.as_mut_ptr(),
                MAX_FRAMES as u32,
                0,
                error.as_mut_ptr(),
                ErrorText::SIZE,
            );
            state.calls = frames[..count as usize]
                .iter()
                .map(|frame| Call {
                    module: wasm_runtime_get_module(frame.instance),
                    func: frame.func_index,
                })
                .collect();
        }
    });
    false
}

/// `thread_manager.c` calls this function when it sets an exception, also on the
/// thread of a [`Wamr::stopper`], where the frames change while it would read
/// them. The interpreter has what [`srepl_wamr_record_calls`] records.
#[unsafe(no_mangle)]
extern "C" fn srepl_wamr_record_nothing(_: *mut ExecEnv) -> bool {
    false
}

/// How many calls a [`Trap`] has. Without a limit, each stack overflow that
/// `env.wasm_try` stops at would copy a stack with hundreds of thousands.
const MAX_FRAMES: usize = 1024;

/// `WASM_LOG_LEVEL_FATAL`.
const LOG_LEVEL_FATAL: u32 = 0;
/// `WASM_IMPORT_EXPORT_KIND_FUNC`.
const KIND_FUNC: u32 = 0;
/// `VALUE_TYPE_ANYREF`.
const TYPE_ANYREF: u8 = 0x6e;

/// Declares types that only WAMR knows.
macro_rules! opaque {
    ($($name:ident)*) => {
        $(#[repr(C)]
        struct $name {
            _opaque: [u8; 0],
        })*
    };
}
opaque!(Module Instance ExecEnv Function FuncType InstantiationArgs);

/// `NativeSymbol` of `lib_export.h`.
#[repr(C)]
struct NativeSymbol {
    symbol: *const c_char,
    function: *mut c_void,
    signature: *const c_char,
    attachment: *mut c_void,
}

/// `wasm_frame_t`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CallFrame {
    instance: *mut Instance,
    module_offset: u32,
    func_index: u32,
    func_offset: u32,
    func_name: *const c_char,
    sp: *mut u32,
    frame_ref: *mut u8,
    lp: *mut u32,
}

/// `wasm_import_t`.
#[repr(C)]
#[derive(Default)]
struct ImportType {
    module_name: *const c_char,
    name: *const c_char,
    kind: u32,
    linked: bool,
    ty: *mut c_void,
}

/// `wasm_export_t`.
#[repr(C)]
#[derive(Default)]
struct ExportType {
    name: *const c_char,
    kind: u32,
    ty: *mut c_void,
}

/// `wasm_ref_type_t`.
#[repr(C)]
struct ValueType {
    value_type: u8,
    nullable: bool,
    heap_type: i32,
}

unsafe extern "C" {
    fn wasm_runtime_init() -> bool;
    fn wasm_runtime_set_log_level(level: u32);
    fn wasm_runtime_register_natives(
        module: *const c_char,
        symbols: *mut NativeSymbol,
        count: u32,
    ) -> bool;
    fn wasm_runtime_is_import_func_linked(module: *const c_char, name: *const c_char) -> bool;

    fn wasm_runtime_load(
        bytes: *mut u8,
        size: u32,
        error: *mut c_char,
        error_size: u32,
    ) -> *mut Module;
    fn wasm_runtime_register_module(
        name: *const c_char,
        module: *mut Module,
        error: *mut c_char,
        error_size: u32,
    ) -> bool;
    fn wasm_runtime_unload_registered_module(module: *mut Module) -> bool;
    fn wasm_runtime_get_import_count(module: *mut Module) -> i32;
    fn wasm_runtime_get_import_type(module: *mut Module, index: i32, import: *mut ImportType);
    fn wasm_runtime_get_export_count(module: *mut Module) -> i32;
    fn wasm_runtime_get_export_type(module: *mut Module, index: i32, export: *mut ExportType);

    fn wasm_runtime_instantiation_args_create(args: *mut *mut InstantiationArgs) -> bool;
    fn wasm_runtime_instantiation_args_destroy(args: *mut InstantiationArgs);
    fn wasm_runtime_instantiation_args_set_default_stack_size(
        args: *mut InstantiationArgs,
        size: u32,
    );
    fn wasm_runtime_instantiation_args_set_linked_inst(
        args: *mut InstantiationArgs,
        first: *mut Instance,
    ) -> bool;
    fn wasm_runtime_instantiation_args_set_wasi_arg(
        args: *mut InstantiationArgs,
        argv: *mut *mut c_char,
        argc: i32,
    );
    fn wasm_runtime_instantiation_args_set_wasi_env(
        args: *mut InstantiationArgs,
        env: *mut *const c_char,
        count: u32,
    );
    fn wasm_runtime_instantiation_args_set_wasi_dir(
        args: *mut InstantiationArgs,
        dirs: *mut *const c_char,
        count: u32,
        mapped: *mut *const c_char,
        mapped_count: u32,
    );
    fn wasm_runtime_instantiation_args_set_wasi_stdio(
        args: *mut InstantiationArgs,
        stdin: i64,
        stdout: i64,
        stderr: i64,
    );
    fn wasm_runtime_instantiate_ex2(
        module: *mut Module,
        args: *const InstantiationArgs,
        error: *mut c_char,
        error_size: u32,
    ) -> *mut Instance;
    fn wasm_runtime_deinstantiate(instance: *mut Instance);
    fn wasm_runtime_get_module(instance: *mut Instance) -> *mut Module;

    fn wasm_runtime_create_exec_env(instance: *mut Instance, stack: u32) -> *mut ExecEnv;
    fn wasm_runtime_destroy_exec_env(env: *mut ExecEnv);
    fn wasm_runtime_get_module_inst(env: *mut ExecEnv) -> *mut Instance;
    fn wasm_runtime_lookup_function(instance: *mut Instance, name: *const c_char) -> *mut Function;
    fn wasm_func_get_param_count(function: *mut Function, instance: *mut Instance) -> u32;
    fn wasm_func_get_result_count(function: *mut Function, instance: *mut Instance) -> u32;
    fn wasm_runtime_call_wasm(
        env: *mut ExecEnv,
        function: *mut Function,
        argc: u32,
        argv: *mut u32,
    ) -> bool;
    fn wasm_runtime_call_func_ref(
        env: *mut ExecEnv,
        function: *mut c_void,
        argc: u32,
        argv: *mut u32,
    ) -> bool;
    fn wasm_func_obj_get_func_type(function: *mut c_void) -> *mut FuncType;
    fn wasm_func_type_get_param_count(ty: *mut FuncType) -> u32;
    fn wasm_func_type_get_result_count(ty: *mut FuncType) -> u32;
    fn wasm_func_type_get_param_type(ty: *mut FuncType, index: u32) -> ValueType;

    fn wasm_runtime_set_exception(instance: *mut Instance, exception: *const c_char);
    fn wasm_runtime_clear_exception(instance: *mut Instance);
    /// Not in `wasm_export.h`, whose `wasm_runtime_terminate` looks for the
    /// `ExecEnv` by the instance, and a call to another cell changes that of an
    /// `ExecEnv`. With no exception it clears the one there is.
    fn wasm_cluster_set_exception(env: *mut ExecEnv, exception: *const c_char);
    /// Not in `wasm_export.h`, whose `wasm_runtime_get_exception` gives a
    /// pointer into the instance.
    fn wasm_runtime_copy_exception(instance: *mut Instance, exception: *mut c_char) -> bool;
    fn wasm_copy_callstack(
        env: *mut ExecEnv,
        frames: *mut CallFrame,
        length: u32,
        skip: u32,
        error: *mut c_char,
        error_size: u32,
    ) -> u32;
}

#[cfg(test)]
mod tests {
    use super::super::LOOP;
    use super::*;
    use std::io::Read;
    use std::os::fd::OwnedFd;
    use std::thread;
    use std::time::Duration;

    fn options() -> Options {
        Options::inherit_stdio().unwrap()
    }

    /// The WASI of [`options`].
    fn wasi() -> Wasi {
        Wasi::inherit_stdio().unwrap()
    }

    fn with_wasi(wasi: Wasi) -> Options {
        Options {
            wasi: Some(wasi),
            ..Options::default()
        }
    }

    fn with(options: Options) -> Wamr {
        let mut runtime = Wamr::new(options).unwrap();
        runtime.start();
        runtime
    }

    /// Instantiates `wat`, whose `imports` imports are of the host, and calls
    /// its `run`.
    fn run(runtime: &mut Wamr, imports: usize, wat: &str) -> Result<(), Why> {
        let wasm = wat::parse_str(wat).unwrap();
        let instance = runtime.instantiate(&wasm, &vec![Import::Host; imports])?;
        let run = runtime.export(&instance, "run").unwrap();
        runtime.call(&run)
    }

    fn trap(result: Result<(), Why>) -> Trap {
        match result {
            Err(Why::Trap(trap)) => trap,
            other => panic!("not a trap: {other:?}"),
        }
    }

    const EMPTY: &str = r#"(module (func (export "run")))"#;

    /// Runs `wat`, a form of [`LOOP`], with a Stop that comes after its byte.
    fn stopped(wat: &str) -> (Wamr, Trap) {
        let (mut reader, writer) = io::pipe().unwrap();
        let mut runtime = with(with_wasi(Wasi {
            stdout: File::from(OwnedFd::from(writer)),
            ..wasi()
        }));
        let flag = runtime.stop.clone();
        let stop = thread::spawn(move || {
            reader.read_exact(&mut [0]).unwrap();
            flag.store(true, Ordering::Relaxed);
        });
        let trap = trap(run(&mut runtime, 2, wat));
        stop.join().unwrap();
        (runtime, trap)
    }

    #[test]
    fn a_stop_ends_a_loop_and_not_the_run_after_it() {
        let (mut runtime, trap) = stopped(LOOP);
        assert_eq!(trap.kind, TrapKind::Interrupt);
        assert_eq!(trap.frames.len(), 1);
        assert_eq!(trap.frames[0].module.as_deref(), Some("forever"));
        assert_eq!(trap.frames[0].func.as_deref(), Some("spin"));
        runtime.start();
        assert_eq!(run(&mut runtime, 0, EMPTY), Ok(()));
    }

    #[test]
    fn a_stop_ends_a_start_function() {
        let wat = LOOP.replace("(export \"run\")", "");
        let wat = wat.replace("(func $spin", "(start $spin) (func $spin");
        let (_, trap) = stopped(&wat);
        assert_eq!(trap.kind, TrapKind::Interrupt);
        assert_eq!(trap.frames[0].func.as_deref(), Some("spin"));
    }

    #[test]
    fn a_cell_does_not_start_after_a_stop() {
        let mut runtime = with(options());
        let wasm = wat::parse_str(EMPTY).unwrap();
        let instance = runtime.instantiate(&wasm, &[]).unwrap();
        let empty = runtime.export(&instance, "run").unwrap();
        runtime.stop();
        let instantiated = runtime.instantiate(&wasm, &[]).map(drop);
        assert_eq!(trap(instantiated).kind, TrapKind::Interrupt);
        assert_eq!(trap(runtime.call(&empty)).kind, TrapKind::Interrupt);
    }

    #[test]
    fn an_unreachable_with_no_stop_is_not_an_interrupt() {
        let wat = r#"(module (func (export "run") unreachable))"#;
        let trap = trap(run(&mut with(options()), 0, wat));
        assert_eq!(trap.kind, TrapKind::Unreachable);
        assert_eq!(Why::Trap(trap).to_string(), "unreachable");
    }

    #[test]
    fn an_unreachable_of_a_cell_that_saw_no_stop_is_not_an_interrupt() {
        let runtime = with(options());
        runtime.stop();
        let ((), state) = runtime.running(|| ());
        let why = runtime.stopped("unreachable".to_string(), state);
        assert_eq!(trap(Err(why)).kind, TrapKind::Unreachable);
        let (answer, state) = runtime.running(|| check_interrupt(null_mut()));
        assert_eq!(answer, 1);
        let why = runtime.stopped("unreachable".to_string(), state);
        assert_eq!(trap(Err(why)).kind, TrapKind::Interrupt);
    }

    #[test]
    fn the_stack_is_that_of_the_options() {
        let calls = |count: u32| {
            format!(
                r#"(module (func $f (param i32)
                    (if (local.get 0) (then (call $f (i32.sub (local.get 0) (i32.const 1))))))
                (func (export "run") (call $f (i32.const {count}))))"#
            )
        };
        assert_eq!(run(&mut with(options()), 0, &calls(100_000)), Ok(()));
        let small = || Options {
            max_wasm_stack: 64 << 10,
            ..options()
        };
        assert_eq!(run(&mut with(small()), 0, &calls(100)), Ok(()));
        let trap = trap(run(&mut with(small()), 0, &calls(100_000)));
        assert_eq!(trap.kind, TrapKind::StackOverflow);
    }

    #[test]
    fn a_stack_overflow_has_the_innermost_frames() {
        let wat = r#"(module (func $f (call $f)) (func $first (export "run") (call $f)))"#;
        let trap = trap(run(&mut with(options()), 0, wat));
        assert_eq!(trap.frames.len(), MAX_FRAMES);
        assert_eq!(trap.frames[MAX_FRAMES - 1].func.as_deref(), Some("f"));
    }

    #[test]
    fn a_full_heap_is_a_trap() {
        // 1 GiB is more than what the first array leaves.
        let half = "(array.new_default $big (i32.const 0x4000000))";
        for code in [
            format!("(global $a (ref $big) {half}) (global (ref $big) {half}) (func (export \"run\"))"),
            format!(
                "(global $a (mut (ref null $big)) (ref.null $big)) (global $b (mut (ref null $big)) (ref.null $big))
                 (func (export \"run\") (global.set $a {half}) (global.set $b {half}))"
            ),
        ] {
            let mut runtime = with(options());
            let wat = format!("(module (type $big (array i64)) {code})");
            let trap = trap(run(&mut runtime, 0, &wat));
            assert_eq!(trap.kind, TrapKind::FullHeap);
            assert_eq!(trap.message, "create array object failed");
            assert_eq!(run(&mut runtime, 0, EMPTY), Ok(()));
        }
    }

    #[test]
    fn a_cycle_is_freed() {
        // 100 objects of 16 MB that point to themselves, which are more than the
        // 1 GiB that a heap can have.
        let wat = r#"(module
            (type $bytes (array (mut i8)))
            (type $t (struct (field $self (mut (ref null $t))) (field (ref $bytes))))
            (func (export "run") (local $n i32) (local $o (ref null $t))
                (loop $l
                    (local.set $o (struct.new $t (ref.null $t)
                        (array.new_default $bytes (i32.const 0x1000000))))
                    (struct.set $t $self (local.get $o) (local.get $o))
                    (local.set $n (i32.add (local.get $n) (i32.const 1)))
                    (br_if $l (i32.lt_u (local.get $n) (i32.const 100))))))"#;
        assert_eq!(run(&mut with(options()), 0, wat), Ok(()));
    }

    /// Says how many texts `list` of WASI has and the bytes that they take, by a
    /// trap when they are not `count` and `size`.
    fn sizes(list: &str, count: usize, size: usize) -> String {
        format!(
            r#"(module (import "wasi_snapshot_preview1" "{list}"
                    (func $sizes (param i32 i32) (result i32)))
                (memory (export "memory") 1)
                (func (export "run")
                    (if (call $sizes (i32.const 0) (i32.const 4)) (then unreachable))
                    (if (i32.ne (i32.load (i32.const 0)) (i32.const {count})) (then unreachable))
                    (if (i32.ne (i32.load (i32.const 4)) (i32.const {size})) (then unreachable))))"#
        )
    }

    #[test]
    fn the_cells_see_the_arguments_and_the_environment() {
        let mut runtime = with(with_wasi(Wasi {
            args: vec!["toy".to_string(), "x".to_string()],
            env: vec![("A".to_string(), "bc".to_string())],
            ..wasi()
        }));
        // Each text ends in a 0.
        assert_eq!(run(&mut runtime, 1, &sizes("args_sizes_get", 2, 6)), Ok(()));
        assert_eq!(
            run(&mut runtime, 1, &sizes("environ_sizes_get", 1, 5)),
            Ok(())
        );
    }

    #[test]
    fn a_file_that_a_cell_opens_is_open_in_the_next() {
        let dir = Dir {
            host: PathBuf::from(env!("CARGO_MANIFEST_DIR")),
            guest: "/src".to_string(),
        };
        let mut runtime = with(with_wasi(Wasi {
            dirs: vec![dir],
            ..wasi()
        }));
        // The first descriptor after the stdio is the directory.
        let opens = r#"(module (import "wasi_snapshot_preview1" "path_open"
                (func $open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
            (memory (export "memory") 1) (data (i32.const 16) "Cargo.toml")
            (global $fd (export "fd") (mut i32) (i32.const -1))
            (func (export "run")
                (if (call $open (i32.const 3) (i32.const 0) (i32.const 16) (i32.const 10)
                        (i32.const 0) (i64.const 2) (i64.const 0) (i32.const 0) (i32.const 0))
                    (then unreachable))
                (global.set $fd (i32.load (i32.const 0)))))"#;
        let reads = r#"(module (import "wasi_snapshot_preview1" "fd_read"
                (func $read (param i32 i32 i32 i32) (result i32)))
            (import "repl" "fd" (global $fd (mut i32)))
            (memory (export "memory") 1) (data (i32.const 0) "\10\00\00\00\0b\00\00\00")
            (func (export "run")
                (if (call $read (global.get $fd) (i32.const 0) (i32.const 1) (i32.const 8))
                    (then unreachable))
                ;; "[wor", of "[workspace]"
                (if (i32.ne (i32.load (i32.const 16)) (i32.const 0x726f775b))
                    (then unreachable))))"#;
        let opens = wat::parse_str(opens).unwrap();
        let opens = runtime.instantiate(&opens, &[Import::Host]).unwrap();
        let [run, fd] = ["run", "fd"].map(|name| runtime.export(&opens, name).unwrap());
        assert_eq!(runtime.call(&run), Ok(()));
        let reads = wat::parse_str(reads).unwrap();
        let reads = runtime.instantiate(&reads, &[Import::Host, Import::Export(&fd)]);
        let run = runtime.export(&reads.unwrap(), "run").unwrap();
        assert_eq!(runtime.call(&run), Ok(()));
    }

    #[test]
    fn a_directory_that_is_not_there_is_refused() {
        let start = |host: &str, guest: &str| {
            let dir = Dir {
                host: host.into(),
                guest: guest.to_string(),
            };
            let options = with_wasi(Wasi {
                dirs: vec![dir],
                ..wasi()
            });
            Wamr::new(options).map(drop).unwrap_err().to_string()
        };
        let message = start("/there/is/no/such", "/");
        assert!(message.contains("/there/is/no/such"), "{message}");
        let message = start("/", "a::b");
        assert!(message.contains("a::b"), "{message}");
        let message = start("/", "c:");
        assert!(message.contains("c:\""), "{message}");
    }

    #[test]
    #[should_panic(expected = "an instance of another runtime")]
    fn an_instance_is_good_for_one_runtime() {
        let wasm = wat::parse_str(EMPTY).unwrap();
        let instance = with(options()).instantiate(&wasm, &[]).unwrap();
        with(options()).export(&instance, "run");
    }

    #[test]
    fn a_failure_is_named_with_the_names_of_the_cell() {
        let long = "x".repeat(200);
        let import = |name: &str, export: &str| Linked {
            module: "repl".to_string(),
            name: name.to_string(),
            kind: Kind::Global,
            origin: Some(Origin {
                module: "srepl-0-1".to_string(),
                export: CString::new(export).unwrap(),
            }),
        };
        let imports = [import("a", "b"), import("c", &long)];
        let of =
            |text: &str| Failure::of(&format!("WASM module instantiate failed: {text}"), &imports);
        for (text, name) in [
            (
                "failed to link import global (srepl-0-1, b)".to_string(),
                "a",
            ),
            // WAMR cuts a long text.
            (
                format!("failed to link import global (srepl-0-1, {}", &long[..50]),
                "c",
            ),
        ] {
            let message = format!("the import `repl.{name}` has another type");
            assert_eq!(of(&text), Failure::NotLinked(message));
        }
        let ran = |text: &str| Failure::Ran(text.to_string());
        assert_eq!(of("Exception: unreachable"), ran("unreachable"));
        assert_eq!(
            of("out of bounds table access"),
            ran("out of bounds table access")
        );
        assert_eq!(
            of("create struct object failed"),
            ran("create struct object failed")
        );
        for text in [
            "allocate memory failed",
            "allocate linear memory failed",
            "failed to allocate bitmaps",
            "too many linked functions",
        ] {
            assert_eq!(of(text), Failure::NoMemory(text.to_string()));
        }
    }

    /// Calls `run` of `wat`, whose imports are `imports`, with a thread that
    /// stops the code until it ends.
    fn struck(runtime: &mut Wamr, wat: &str, imports: &[Import<'_, Export>]) -> Trap {
        let wasm = wat::parse_str(wat).unwrap();
        let cell = runtime.instantiate(&wasm, imports).unwrap();
        let run = runtime.export(&cell, "run").unwrap();
        let stop = runtime.stopper();
        let ended = Arc::new(AtomicBool::new(false));
        let thread = thread::spawn({
            let ended = ended.clone();
            move || {
                // The code runs by then, or does not start at all.
                thread::sleep(Duration::from_millis(5));
                while !ended.load(Ordering::Relaxed) {
                    stop();
                    thread::sleep(Duration::from_millis(1));
                }
            }
        });
        let result = runtime.call(&run);
        ended.store(true, Ordering::Relaxed);
        thread.join().unwrap();
        runtime.start();
        trap(result)
    }

    #[test]
    fn the_stopper_ends_a_loop_that_does_not_ask() {
        let mut runtime = with(options());
        let first = r#"(module
            (func (export "spin") (loop $l (br $l)))
            (func (export "nothing")))"#;
        let first = wat::parse_str(first).unwrap();
        let first = runtime.instantiate(&first, &[]).unwrap();
        let [spin, nothing] = ["spin", "nothing"].map(|n| runtime.export(&first, n).unwrap());
        let cell = |code: &str| {
            format!(
                r#"(module
                    (import "repl" "spin" (func $spin)) (import "repl" "nothing" (func $nothing))
                    (import "env" "wasm_try" (func $try (param funcref anyref) (result i32)))
                    (elem declare func $f)
                    (func $f (param anyref) (call $spin))
                    (func (export "run") {code}))"#
            )
        };
        let imports = [
            Import::Export(&spin),
            Import::Export(&nothing),
            Import::Host,
        ];
        for code in [
            "(loop $l (br $l))",
            "(call $spin)",
            "(loop $l (call $nothing) (br $l))",
            "(loop $l (drop (call $try (ref.func $f) (ref.null any))) (br $l))",
        ] {
            for _ in 0..10 {
                let trap = struck(&mut runtime, &cell(code), &imports);
                assert_eq!(trap.kind, TrapKind::Interrupt, "{code}");
                assert_eq!(trap.frames, [], "{code}");
                assert_eq!(runtime.call(&nothing), Ok(()), "{code}");
            }
        }
    }

    #[test]
    fn the_stopper_stops_the_cells_until_the_next_run() {
        let mut runtime = with(options());
        let wasm = wat::parse_str(EMPTY).unwrap();
        let cell = runtime.instantiate(&wasm, &[]).unwrap();
        let empty = runtime.export(&cell, "run").unwrap();
        let stop = runtime.stopper();
        stop();
        assert_eq!(trap(runtime.call(&empty)).kind, TrapKind::Interrupt);
        runtime.start();
        assert_eq!(runtime.call(&empty), Ok(()));
        // One can outlive the runtime.
        drop(runtime);
        stop();
    }

    #[test]
    fn a_cell_goes_on_after_an_overflow_in_a_call_back() {
        // WAMR makes an `ExecEnv` for an instance at the first call from another
        // one. It has that of the first cell before the overflow, and makes that
        // of the second in the call where the overflow is.
        let first = r#"(module (type $f (func))
            (table (export "table") 1 funcref)
            (func (export "nothing"))
            (func $deep (export "deep") (call $deep) (call $deep))
            (func (export "back") (call_indirect (type $f) (i32.const 0))))"#;
        let warms = r#"(module (import "repl" "nothing" (func $nothing))
            (func (export "run") (call $nothing)))"#;
        let second = r#"(module
            (import "repl" "table" (table 1 funcref)) (import "repl" "deep" (func $deep))
            (import "env" "wasm_try" (func $try (param funcref anyref) (result i32)))
            (global $steps (export "steps") (mut i32) (i32.const 0))
            (elem (i32.const 0) $catch) (elem declare func $f)
            (func $f (param anyref) (call $deep))
            (func $catch (local $n i32)
                (global.set $steps (call $try (ref.func $f) (ref.null any)))
                (loop $l (br_if $l (i32.lt_u
                    (local.tee $n (i32.add (local.get $n) (i32.const 1))) (i32.const 10))))
                (global.set $steps (i32.add (global.get $steps) (i32.const 1)))))"#;
        let checks = r#"(module (import "repl" "steps" (global $steps (mut i32)))
            (func (export "run") (if (i32.ne (global.get $steps) (i32.const 2)) (then unreachable))))"#;
        let mut runtime = with(options());
        let mut cell = |wat: &str, imports: &[Option<&Export>], names: &[&str]| -> Vec<Export> {
            let imports: Vec<_> = imports
                .iter()
                .map(|import| import.map_or(Import::Host, Import::Export))
                .collect();
            let cell = runtime.instantiate(&wat::parse_str(wat).unwrap(), &imports);
            let cell = cell.unwrap();
            let export = |name: &&str| runtime.export(&cell, name).unwrap();
            names.iter().map(export).collect()
        };
        let first = cell(first, &[], &["table", "nothing", "deep", "back"]);
        let warms = cell(warms, &[Some(&first[1])], &["run"]);
        let second = cell(
            second,
            &[Some(&first[0]), Some(&first[2]), None],
            &["steps"],
        );
        let checks = cell(checks, &[Some(&second[0])], &["run"]);
        for run in [&warms[0], &first[3], &checks[0]] {
            assert_eq!(runtime.call(run), Ok(()));
        }
    }

    #[test]
    fn a_trap_in_a_function_of_the_host_has_its_frame() {
        let wat = r#"(module (import "env" "check_interrupt" (func (result i32)))
            (import "env" "wasm_try" (func $try (param funcref anyref) (result i32)))
            (func (export "run") (drop (call $try (ref.null func) (ref.null any)))))"#;
        let trap = trap(run(&mut with(options()), 2, wat));
        let indices: Vec<_> = trap.frames.iter().map(|f| f.index).collect();
        assert_eq!(indices, [Some(1), Some(2)]);
    }

    #[test]
    fn what_wamr_says_of_a_full_heap_is_known() {
        for exception in [
            "allocate memory failed",
            "create array object failed",
            "create exception object failed",
            "create externref object failed",
            "create rtt type failed",
            "create struct object failed",
            "out of memory",
        ] {
            assert_eq!(kind(exception), TrapKind::FullHeap, "{exception}");
        }
    }

    #[test]
    fn without_wasi_a_cell_has_only_proc_exit() {
        let mut runtime = with(Options::default());
        for name in ["fd_close", "args_sizes_get"] {
            let wat = format!(
                r#"(module (import "wasi_snapshot_preview1" "{name}"
                    (func (param i32 i32) (result i32))) (func (export "run")))"#
            );
            let why = run(&mut runtime, 1, &wat).unwrap_err();
            assert!(matches!(why, Why::NoImport { .. }), "{why:?}");
        }
        let exits = r#"(module
            (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
            (memory (export "memory") 1) (func (export "run") (call $exit (i32.const 3))))"#;
        assert_eq!(run(&mut runtime, 1, exits), Err(Why::Exit(3)));
        drop(runtime);
        // The stdio of the process is still open.
        Wasi::inherit_stdio().unwrap();
    }

    #[test]
    fn an_import_with_a_line_before_its_name_is_another() {
        let wat = r#"(module (import "env" "_check_interrupt" (func (result i32)))
            (func (export "run")))"#;
        let why = run(&mut with(options()), 1, wat).unwrap_err();
        assert!(matches!(why, Why::NoImport { .. }), "{why:?}");
    }

    #[test]
    fn a_large_constant_takes_the_start_stack_of_the_options() {
        // Its 10,000 objects are on the stack until the array has them.
        let objects = "struct.new_default $t\n".repeat(10_000);
        let wat = format!(
            r#"(module (type $t (struct)) (type $list (array (ref $t)))
                (global $l (mut (ref null $list)) (ref.null $list))
                (func $start {objects} array.new_fixed $list 10000 global.set $l) (start $start)
                (func (export "run")))"#
        );
        let start = |start_stack| {
            let options = Options {
                start_stack,
                ..Options::default()
            };
            run(&mut with(options), 0, &wat)
        };
        assert_eq!(trap(start(64 << 10)).kind, TrapKind::StackOverflow);
        assert_eq!(start(1 << 20), Ok(()));
    }
}
