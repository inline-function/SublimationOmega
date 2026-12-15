//! Sublimation Omega LLVM backend.
//!
//! Reads a `.sir` package (via `subl-ir`, so container magic / format / schema
//! fingerprint / CRC are all validated by the shared parser) and lowers the
//! HIR to LLVM IR text. A CLI (see `main.rs`) then drives `clang` when it is
//! available to produce a native executable.
//!
//! # Value representation
//!
//! Every language value is one `i64` word:
//!
//! * `Nat` / `Int` / `Rat` integers: `(n << 3)`, range `[-2^60, 2^60-1]`.
//! * `Str`: pointer to a headered buffer, tagged `| 1`.
//! * function values (closures): pointer tagged `| 2`.
//! * heap values (structs, tuples, trait values, dictionaries, `IO` thunks,
//!   rationals): pointer tagged `| 3`. The first word is a kind constant.
//! * `Bool`: `4` (false) / `5` (true); `Null`: `6`.
//!
//! Generic functions are emitted once with fully-erased type parameters
//! (`Param -> Any`), matching the JS backend's untyped runtime: the same
//! function works for every instantiation, and closures are monomorphised by
//! their captured environment instead.
//!
//! `IO[T]` is a thunk: constructing an action is pure, and running it (the
//! entry point, `do` sequencing, `bind`) performs the effects. This matches the
//! JS backend's `{ run }` objects.

mod runtime;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as ProcCommand;

use anyhow::{anyhow, bail, Context, Result};
use subl_ir::{
    BinOp, Callee, Def, DefId, ExprId, ExprKind, FunDef, FunKind, IrFile, MethodResolution,
    Pattern, Prim, Type, TypeId,
};

/// Options controlling [`build`].
#[derive(Clone, Debug, Default)]
pub struct BuildOptions {
    /// Only write `main.ll` (no object / bitcode / executable).
    pub ir_only: bool,
    /// Also emit `main.o` (via `clang -c` or `llc`).
    pub object: bool,
    /// Also emit `main.bc` bitcode (via `clang -emit-llvm`).
    pub bitcode: bool,
}

/// What [`build`] produced.
#[derive(Clone, Debug)]
pub struct BuildReport {
    pub ll_path: PathBuf,
    pub object_path: Option<PathBuf>,
    pub bitcode_path: Option<PathBuf>,
    pub exe_path: Option<PathBuf>,
    /// Non-fatal notes.
    pub warnings: Vec<String>,
}

type Subst = BTreeMap<u32, TypeId>;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cat {
    Nat,
    Int,
    Bool,
    Str,
    Null,
    Rat,
    Any,
    Struct(DefId),
    Union,
    Tuple(usize),
    Fun,
    Trait,
}

/// Lower `ir` to LLVM IR assembly text. Pure: does not touch the filesystem.
pub fn emit_ir(ir: &IrFile) -> Result<String> {
    let mut gen = Gen::new(ir)?;
    gen.run()
}

/// Debug helper: the hand-written runtime as a standalone module (used by
/// `examples/emit_runtime.rs` to type-check the runtime IR with clang).
pub fn runtime_for_debug() -> String {
    let mut out = String::new();
    out.push_str(runtime::RUNTIME_GLOBALS);
    out.push_str(runtime::RUNTIME);
    out.push_str("define i32 @main() {\nentry:\n  ret i32 0\n}\n");
    out
}

/// Write `main.ll` into `out_dir` (mirrors `subl_backend_js::emit`).
pub fn emit(ir: &IrFile, out_dir: &Path) -> Result<PathBuf> {
    fs::create_dir_all(out_dir)
        .with_context(|| format!("create output dir {} failed", out_dir.display()))?;
    let text = emit_ir(ir)?;
    let path = out_dir.join("main.ll");
    fs::write(&path, text).with_context(|| format!("write {} failed", path.display()))?;
    Ok(path)
}

/// Full build: write `main.ll`, then (unless `ir_only`) link a native
/// executable with `clang` when available.
pub fn build(ir: &IrFile, out_dir: &Path, opts: &BuildOptions) -> Result<BuildReport> {
    fs::create_dir_all(out_dir)
        .with_context(|| format!("create output dir {} failed", out_dir.display()))?;
    let text = emit_ir(ir)?;
    let ll_path = out_dir.join("main.ll");
    fs::write(&ll_path, text).with_context(|| format!("write {} failed", ll_path.display()))?;

    let mut report = BuildReport {
        ll_path: ll_path.clone(),
        object_path: None,
        bitcode_path: None,
        exe_path: None,
        warnings: Vec::new(),
    };
    if opts.ir_only {
        return Ok(report);
    }

    let clang = find_tool("SUBL_LLVM_CLANG", "clang");
    let llc = find_tool("SUBL_LLC", "llc");

    if opts.bitcode {
        match &clang {
            Some(cc) => {
                let bc = out_dir.join("main.bc");
                run_tool(
                    cc,
                    &[
                        "-c",
                        "-emit-llvm",
                        ll_path.to_str().unwrap_or("main.ll"),
                        "-o",
                        bc.to_str().unwrap_or("main.bc"),
                    ],
                )?;
                report.bitcode_path = Some(bc);
            }
            None => report.warnings.push(
                "no clang found: skipping bitcode output (install clang or set SUBL_LLVM_CLANG)"
                    .into(),
            ),
        }
    }

    if opts.object && report.object_path.is_none() {
        report.object_path = compile_object(&ll_path, out_dir, clang.as_deref(), llc.as_deref())?;
    }

    match clang {
        Some(cc) => {
            let exe_name = if cfg!(windows) {
                "program.exe"
            } else {
                "program"
            };
            let exe = out_dir.join(exe_name);
            let mut args = vec![
                ll_path.to_str().unwrap_or("main.ll").to_string(),
                "-o".to_string(),
                exe.to_str().unwrap_or("program").to_string(),
            ];
            // Threads and TLS need libpthread (Linux glibc) and OpenSSL for
            // the TLS roots; missing libraries are a link-time error only if
            // the program actually references them.
            if cfg!(target_os = "linux") {
                args.push("-lpthread".to_string());
            }
            args.push("-lssl".to_string());
            args.push("-lcrypto".to_string());
            match run_tool_owned(&cc, &args) {
                Ok(()) => {}
                Err(e) => {
                    // Systems without libssl.so symlinks (only .so.3) need the
                    // explicit soname form.
                    let mut alt = args.clone();
                    alt.retain(|a| a != "-lssl" && a != "-lcrypto");
                    alt.push("-l:libssl.so.3".to_string());
                    alt.push("-l:libcrypto.so.3".to_string());
                    run_tool_owned(&cc, &alt).map_err(|_| e)?;
                }
            }
            report.exe_path = Some(exe);
        }
        None => {
            if report.object_path.is_none() {
                if let Some(obj) = compile_object(&ll_path, out_dir, None, llc.as_deref())? {
                    report.object_path = Some(obj);
                }
            }
            bail!(
                "LLVM IR written to {} but no `clang` on PATH to link an executable \
                 (tried $SUBL_LLVM_CLANG, then `clang`); install clang/llvm \
                 (`apt-get install -y clang llvm`) or link manually, e.g. \
                 `clang {} -o program`",
                ll_path.display(),
                ll_path.display()
            );
        }
    }
    Ok(report)
}

fn compile_object(
    ll_path: &Path,
    out_dir: &Path,
    clang: Option<&str>,
    llc: Option<&str>,
) -> Result<Option<PathBuf>> {
    let obj = out_dir.join("main.o");
    let ll = ll_path.to_str().unwrap_or("main.ll");
    let o = obj.to_str().unwrap_or("main.o");
    if let Some(cc) = clang {
        run_tool(cc, &["-c", ll, "-o", o])?;
        return Ok(Some(obj));
    }
    if let Some(llc_bin) = llc {
        run_tool(llc_bin, &["-filetype=obj", ll, "-o", o])?;
        return Ok(Some(obj));
    }
    Ok(None)
}

fn find_tool(env: &str, prog: &str) -> Option<String> {
    if let Ok(v) = std::env::var(env) {
        if !v.trim().is_empty() {
            return Some(v);
        }
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(prog);
        if cand.is_file() {
            return Some(cand.to_string_lossy().into_owned());
        }
        let cand_exe = dir.join(format!("{prog}.exe"));
        if cand_exe.is_file() {
            return Some(cand_exe.to_string_lossy().into_owned());
        }
    }
    None
}

fn run_tool(prog: &str, args: &[&str]) -> Result<()> {
    let owned: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    run_tool_owned(prog, &owned)
}

fn run_tool_owned(prog: &str, args: &[String]) -> Result<()> {
    let out = ProcCommand::new(prog)
        .args(args)
        .output()
        .with_context(|| format!("failed to run {prog}"))?;
    if !out.status.success() {
        bail!(
            "{} {} failed ({}):\n{}",
            prog,
            args.join(" "),
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Type helpers
// ---------------------------------------------------------------------------

fn resolve(ir: &IrFile, mut ty: TypeId, subst: &Subst) -> TypeId {
    loop {
        match ir.types.get(ty) {
            Type::Param(u) => match subst.get(u) {
                Some(next) => ty = *next,
                None => return ty,
            },
            Type::Contract { base, .. } => ty = *base,
            _ => return ty,
        }
    }
}

fn categorize(ir: &IrFile, ty: TypeId, subst: &Subst) -> Cat {
    let ty = resolve(ir, ty, subst);
    match ir.types.get(ty).clone() {
        Type::Prim(p) => match p {
            Prim::Nat => Cat::Nat,
            Prim::Int => Cat::Int,
            Prim::Bool => Cat::Bool,
            Prim::Str => Cat::Str,
            Prim::Null => Cat::Null,
            Prim::Rat => Cat::Rat,
            Prim::Any | Prim::Nothing => Cat::Any,
        },
        Type::Named { def, .. } => {
            if ir.types.struct_def(def).is_some() {
                Cat::Struct(def)
            } else if ir.types.trait_def(def).is_some() {
                Cat::Trait
            } else if ir.types.union_def(def).is_some() || ir.types.alias_def(def).is_some() {
                Cat::Union
            } else {
                Cat::Any
            }
        }
        Type::Union(_) => Cat::Union,
        Type::Tuple(items) => Cat::Tuple(items.len()),
        Type::Fun { .. } => Cat::Fun,
        Type::Io(inner) => categorize(ir, inner, subst),
        Type::App { .. } | Type::Forall { .. } | Type::Dict(_) => Cat::Any,
        Type::Param(_) | Type::Contract { .. } => Cat::Any,
    }
}

/// If `ty` denotes a union, return its (substituted) member types.
fn union_members(ir: &IrFile, ty: TypeId, subst: &Subst) -> Option<Vec<TypeId>> {
    let ty = resolve(ir, ty, subst);
    let sub_member = |members: &[TypeId], param_subst: &Subst| -> Vec<TypeId> {
        members
            .iter()
            .map(|m| resolve(ir, *m, param_subst))
            .collect()
    };
    match ir.types.get(ty).clone() {
        Type::Union(members) => Some(sub_member(&members, subst)),
        Type::Named { def, args } => {
            let args: Vec<TypeId> = args.iter().map(|a| resolve(ir, *a, subst)).collect();
            if let Some(union) = ir.types.union_def(def) {
                let mut merged = subst.clone();
                for (i, a) in args.iter().enumerate() {
                    merged.insert(i as u32, *a);
                }
                return Some(sub_member(&union.members.clone(), &merged));
            }
            if let Some(alias) = ir.types.alias_def(def) {
                let mut merged = subst.clone();
                for (i, a) in args.iter().enumerate() {
                    merged.insert(i as u32, *a);
                }
                return union_members(ir, alias.target, &merged);
            }
            None
        }
        _ => None,
    }
}

fn sanitize(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '$') {
            out.push(ch);
        } else if ch.is_ascii() {
            out.push('_');
        } else {
            out.push('u');
            out.push_str(&format!("{:x}", ch as u32));
        }
    }
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    out
}

fn quote_llvm_string_unescaped(bytes: &[u8]) -> String {
    let mut out = String::new();
    for &b in bytes {
        match b {
            b'"' => out.push_str("\\22"),
            b'\\' => out.push_str("\\5C"),
            0x20..=0x7e => out.push(b as char),
            _ => out.push_str(&format!("\\{:02X}", b)),
        }
    }
    out
}

fn self_type_of_alias(ir: &IrFile, def: DefId) -> TypeId {
    for (i, ty) in ir.types.types.iter().enumerate() {
        if let Type::Named { def: d, .. } = ty {
            if *d == def {
                return TypeId(i as u32);
            }
        }
    }
    TypeId(6)
}

fn quote_llvm_string(s: &str) -> String {
    let mut out = String::from("\"");
    for b in s.bytes() {
        match b {
            b'"' => out.push_str("\\22"),
            b'\\' => out.push_str("\\5C"),
            0x20..=0x7e => out.push(b as char),
            _ => out.push_str(&format!("\\{:02X}", b)),
        }
    }
    out.push('"');
    out
}

// ---------------------------------------------------------------------------
// Generator
// ---------------------------------------------------------------------------

/// A variable slot: an LLVM alloca in the current function plus its static type.
#[derive(Clone)]
struct Slot {
    ptr: String,
    ty: TypeId,
}

/// How an `if`/`when` continuation ends.
#[derive(Clone, Copy, PartialEq)]
enum TailExit {
    /// Terminated normally (ret / br to a merge block).
    Normal,
    /// Every path diverged (continue / trap): nothing to merge.
    Diverged,
}

struct Gen<'a> {
    ir: &'a IrFile,
    funs: HashMap<DefId, &'a FunDef>,

    // global tables
    str_lits: Vec<String>,
    str_index: HashMap<String, usize>,
    aliases: HashMap<TypeId, TypeId>,
    struct_tags: HashMap<DefId, i64>,
    field_ids: HashMap<String, i64>,

    // output
    func_texts: Vec<String>,
    lambda_queue: VecDeque<LambdaJob>,
    lambda_id: u32,

    // per-function state
    blocks: Vec<(String, Vec<String>)>,
    cur: usize,
    entry_lines: Vec<String>,
    tmp: u32,
    blk: u32,
    scopes: Vec<HashMap<String, Slot>>,
    cur_name: String,
    loop_label: Option<String>,
    tail_param_slots: Vec<(String, TypeId)>, // (alloca slot, static type)
    /// Captures of not-yet-initialised bindings (recursive local functions):
    /// (name, closure object word, env index) patched when the binding lands.
    pending_captures: Vec<(String, String, i64)>,
}

#[derive(Clone)]
struct LambdaJob {
    ll_name: String,
    params: Vec<(String, TypeId)>,
    body: ExprId,
    captures: Vec<(String, TypeId)>,
    /// The function that lexically contains the lambda (for diagnostics and
    /// for `loop_label` isolation: lambdas never inherit an outer TCO loop).
    outer_name: String,
}

impl<'a> Gen<'a> {
    fn new(ir: &'a IrFile) -> Result<Self> {
        let mut funs = HashMap::new();
        for def in &ir.hir.defs {
            let Def::Fun(f) = def;
            funs.insert(f.id, f);
        }
        // Expand aliases so generic aliases (`type PairList[T] = List[Pair[T, T]]`)
        // resolve structurally.
        let mut aliases = HashMap::new();
        for alias in &ir.types.aliases {
            let mut subst = Subst::new();
            for (i, _) in alias.type_params.iter().enumerate() {
                subst.insert(i as u32, TypeId(6)); // Any
            }
            let target = resolve(ir, alias.target, &subst);
            aliases.insert(self_type_of_alias(ir, alias.id), target);
        }
        let mut struct_tags = HashMap::new();
        for (i, st) in ir.types.structs.iter().enumerate() {
            if !st.opaque {
                struct_tags.insert(st.id, i as i64);
            }
        }
        Ok(Gen {
            ir,
            funs,
            str_lits: Vec::new(),
            str_index: HashMap::new(),
            aliases,
            struct_tags,
            field_ids: HashMap::new(),
            func_texts: Vec::new(),
            lambda_queue: VecDeque::new(),
            lambda_id: 0,
            blocks: Vec::new(),
            cur: 0,
            entry_lines: Vec::new(),
            tmp: 0,
            blk: 0,
            scopes: Vec::new(),
            cur_name: String::new(),
            loop_label: None,
            tail_param_slots: Vec::new(),
            pending_captures: Vec::new(),
        })
    }

    fn subst_any(&self) -> Subst {
        // All type parameters are erased to Any: the runtime is untyped, like
        // the JS backend, so one instance per function suffices.
        Subst::new()
    }

    fn fun_name(&self, def: DefId) -> String {
        format!("subl_fn_{}", sanitize(&self.ir.symbols.get(def).mangled))
    }

    fn intern_str(&mut self, s: &str) -> usize {
        if let Some(i) = self.str_index.get(s) {
            return *i;
        }
        let i = self.str_lits.len();
        self.str_lits.push(s.to_string());
        self.str_index.insert(s.to_string(), i);
        i
    }

    fn field_id(&mut self, name: &str) -> i64 {
        if let Some(id) = self.field_ids.get(name) {
            return *id;
        }
        let id = self.field_ids.len() as i64;
        self.field_ids.insert(name.to_string(), id);
        id
    }

    // -- module ------------------------------------------------------------

    fn run(&mut self) -> Result<String> {
        let entry = self
            .ir
            .header
            .entry
            .ok_or_else(|| anyhow!("no entry point in IR header (header.entry is None)"))?;
        let entry_fun = self
            .funs
            .get(&entry)
            .copied()
            .ok_or_else(|| anyhow!("entry DefId({}) has no function definition", entry.0))?;
        if !entry_fun.params.is_empty() {
            bail!(
                "entry function `{}` takes {} parameters; LLVM backend entry must take none",
                entry_fun.name,
                entry_fun.params.len()
            );
        }

        for def in &self.ir.hir.defs {
            let Def::Fun(fun) = def;
            match fun.kind {
                FunKind::Theorem => continue,
                FunKind::Root => continue,
                _ => {}
            }
            let text = self
                .gen_function(fun)
                .with_context(|| format!("generating function `{}`", fun.name))?;
            self.func_texts.push(text);
        }
        while let Some(job) = self.lambda_queue.pop_front() {
            let text = self
                .gen_lambda(&job)
                .with_context(|| format!("generating lambda in `{}`", job.outer_name))?;
            self.func_texts.push(text);
        }

        let mut out = String::new();
        out.push_str(&format!(
            "; ModuleID = 'subl-main'\n; generated by subl-backend-llvm from .sir entry `{}`\n\n",
            self.ir.symbols.get(entry).mangled
        ));

        // String literal globals: { i64 header, bytes, NUL }.
        for (i, lit) in self.str_lits.iter().enumerate() {
            let bytes = lit.as_bytes();
            out.push_str(&format!(
                "@.s.b{} = private unnamed_addr constant [{} x i8] c\"\\01\\00\\00\\00\\00\\00\\00\\00{}\\00\", align 16\n",
                i,
                bytes.len() + 9,
                quote_llvm_string_unescaped(bytes)
            ));
        }
        if !self.str_lits.is_empty() {
            out.push('\n');
        }
        // Field descriptor tables, one per struct: [n x i64] pairs of
        // (field id, byte offset); offset 8+8i.
        for st in &self.ir.types.structs {
            if st.opaque {
                continue;
            }
            let tag = self.struct_tags.get(&st.id).copied().unwrap_or(0);
            let n = st.fields.len();
            let mut entries: Vec<String> = vec![format!("i64 {}", n)];
            for (i, field) in st.fields.iter().enumerate() {
                let fid = self.field_ids.get(&field.name).copied().unwrap_or(0);
                entries.push(format!("i64 {}", fid));
                entries.push(format!("i64 {}", 8 + 8 * i));
            }
            out.push_str(&format!(
                "@.fd.{} = private unnamed_addr constant [{} x i64] [{}]\n",
                tag,
                entries.len(),
                entries.join(", ")
            ));
        }
        out.push('\n');

        out.push_str(runtime::RUNTIME_GLOBALS);
        out.push_str(runtime::RUNTIME);
        out.push_str(&self.field_dispatch());
        out.push('\n');
        for text in &self.func_texts {
            out.push_str(text);
            out.push('\n');
        }
        let entry_name = self.fun_name(entry);
        let entry_ret = entry_fun.ret;
        let is_io = matches!(self.ir.types.get(entry_ret), Type::Io(_));
        out.push_str("define i32 @main() {\nentry:\n");
        out.push_str(&format!("  %r = call i64 @{}()\n", entry_name));
        if is_io {
            out.push_str("  %u = call i64 @rt_run_io(i64 %r)\n");
        }
        out.push_str("  call void @rt_rc_report()\n");
        out.push_str("  ret i32 0\n}\n");
        Ok(out)
    }

    fn field_dispatch(&self) -> String {
        let mut out = String::new();
        out.push_str("define ptr @rt_field_desc(i64 %tag) {\nentry:\n");
        let mut tags: Vec<i64> = self.struct_tags.values().copied().collect();
        tags.sort_unstable();
        for t in tags {
            out.push_str(&format!("  %is{} = icmp eq i64 %tag, {}\n  br i1 %is{}, label %d{}, label %n{}\n", t, t, t, t, t));
            out.push_str(&format!("d{}:\n  ret ptr @.fd.{}\n", t, t));
            out.push_str(&format!("n{}:\n", t));
        }
        out.push_str("  call void @rt_match_fail()\n  unreachable\n}\n");
        out
    }

    // -- per-function helpers ----------------------------------------------

    fn fresh(&mut self) -> String {
        self.tmp += 1;
        format!("%t{}", self.tmp)
    }

    fn emit(&mut self, line: String) {
        let cur = self.cur;
        self.blocks[cur].1.push(line);
    }

    fn new_label(&mut self, prefix: &str) -> String {
        self.blk += 1;
        format!("{}_{}", prefix, self.blk)
    }

    fn switch(&mut self, label: &str) {
        if let Some(i) = self.blocks.iter().position(|(l, _)| l == label) {
            self.cur = i;
        } else {
            self.blocks.push((label.to_string(), Vec::new()));
            self.cur = self.blocks.len() - 1;
        }
    }

    fn current_terminated(&self) -> bool {
        self.blocks[self.cur]
            .1
            .last()
            .map(|l| {
                let l = l.trim_start();
                l.starts_with("ret ")
                    || l.starts_with("br ")
                    || l.starts_with("unreachable")
                    || l.starts_with("switch ")
            })
            .unwrap_or(false)
    }

    fn terminate_with_ret0(&mut self) {
        if !self.current_terminated() {
            self.emit("ret i64 0".to_string());
        }
    }

    fn alloca_slot(&mut self, ty: TypeId) -> String {
        let slot = self.fresh();
        self.entry_lines.push(format!("{} = alloca i64", slot));
        slot
    }

    fn store(&mut self, slot: &str, val: &str) {
        self.emit(format!("store i64 {}, ptr {}", val, slot));
    }

    fn load(&mut self, slot: &str) -> String {
        let t = self.fresh();
        self.emit(format!("{} = load i64, ptr {}", t, slot));
        t
    }

    fn bind(&mut self, name: &str, slot: String, ty: TypeId) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), Slot { ptr: slot, ty });
        }
    }

    fn lookup(&self, name: &str) -> Result<Slot> {
        for scope in self.scopes.iter().rev() {
            if let Some(slot) = scope.get(name) {
                return Ok(slot.clone());
            }
        }
        bail!("unknown variable `{}` in function `{}`", name, self.cur_name)
    }

    fn assign(&mut self, name: &str, val: &str) -> Result<()> {
        let slot = self.lookup(name)?;
        self.store(&slot.ptr, val);
        Ok(())
    }

    fn call(&mut self, ret: &str, name: &str, args: &[String]) -> String {
        let t = self.fresh();
        let a: Vec<String> = args.iter().map(|x| format!("i64 {}", x)).collect();
        if ret.is_empty() {
            self.emit(format!("{} = call i64 @{}({})", t, name, a.join(", ")));
        } else {
            self.emit(format!("{} = call {} @{}({})", t, ret, name, a.join(", ")));
        }
        t
    }

    fn call_void(&mut self, name: &str, args: &[String]) {
        let a: Vec<String> = args.iter().map(|x| format!("i64 {}", x)).collect();
        self.emit(format!("call void @{}({})", name, a.join(", ")));
    }

    fn str_word(&mut self, s: &str) -> String {
        let i = self.intern_str(s);
        let t = self.fresh();
        self.emit(format!("{} = ptrtoint ptr @.s.b{} to i64", t, i));
        let o = self.fresh();
        self.emit(format!("{} = or i64 {}, 1", o, t));
        o
    }

    fn str_global_word(&self, g: &str) -> String {
        format!("or i64 ptrtoint (ptr {} to i64), 1", g)
    }

    fn int_word(&mut self, n: i64) -> String {
        if (-(1i64 << 60)..(1i64 << 60)).contains(&n) {
            return ((n as u64) << 3).to_string();
        }
        // Large literal: materialise via a global constant and runtime check.
        format!("0 ; literal {} out of range", n)
    }

    fn alloc_words(&mut self, n: i64) -> String {
        let t = self.fresh();
        self.emit(format!("{} = call i64 @rt_alloc_words(i64 {})", t, n));
        t
    }

    fn store_word(&mut self, obj: &str, idx: i64, val: &str) {
        self.emit(format!(
            "call void @rt_store_word(i64 {}, i64 {}, i64 {})",
            obj, idx, val
        ));
    }

    fn make_struct(&mut self, def: DefId, fields: &[String]) -> String {
        let tag = self.struct_tags.get(&def).copied().unwrap_or(0);
        let kind = 1000000 + tag;
        let obj = self.alloc_words(1 + fields.len() as i64);
        self.store_word(&obj, 0, &kind.to_string());
        for (i, f) in fields.iter().enumerate() {
            let i = i as i64 + 1;
            self.store_word(&obj, i, f);
        }
        // The allocator reserves one trailing word for the rc header.
        self.store_word(&obj, fields.len() as i64 + 1, "1");
        obj
    }

    fn make_tuple(&mut self, items: &[String]) -> String {
        let n = items.len() as i64;
        let kind = 2000000 + n;
        let obj = self.alloc_words(1 + n);
        self.store_word(&obj, 0, &kind.to_string());
        for (i, item) in items.iter().enumerate() {
            self.store_word(&obj, i as i64 + 1, item);
        }
        self.store_word(&obj, n + 1, "1");
        obj
    }

    fn make_word_struct(&mut self, kind: i64, fields: &[String]) -> String {
        let obj = self.alloc_words(1 + fields.len() as i64);
        self.store_word(&obj, 0, &kind.to_string());
        for (i, f) in fields.iter().enumerate() {
            self.store_word(&obj, i as i64 + 1, f);
        }
        self.store_word(&obj, fields.len() as i64 + 1, "1");
        obj
    }

    // -- function assembly -------------------------------------------------

    fn assemble(&self, name: &str, params: &[String], ret: &str) -> String {
        let mut out = format!("define {} @{}({}) {{\n", ret, name, params.join(", "));
        for (bi, (label, lines)) in self.blocks.iter().enumerate() {
            out.push_str(&format!("{}:\n", label));
            if bi == 0 {
                for l in &self.entry_lines {
                    out.push_str(&format!("  {}\n", l));
                }
            }
            for l in lines {
                for piece in l.split('\n') {
                    out.push_str(&format!("  {}\n", piece));
                }
            }
        }
        out.push_str("}\n");
        out
    }

    fn gen_function(&mut self, fun: &FunDef) -> Result<String> {
        self.cur_name = fun.name.clone();
        self.blocks = vec![("entry".to_string(), Vec::new())];
        self.cur = 0;
        self.entry_lines = Vec::new();
        self.tmp = 0;
        self.blk = 0;
        self.scopes = vec![HashMap::new()];
        self.loop_label = None;
        self.tail_param_slots = Vec::new();

        if fun.kind == FunKind::Opaque {
            let msg = self.str_word(&format!("opaque function `{}` called at runtime", fun.name));
            self.emit(format!("call void @rt_trap_word(i64 {})", msg));
            self.emit("unreachable".to_string());
            let name = self.fun_name(fun.id);
            return Ok(self.assemble(&name, &[], "i64"));
        }

        let mut param_decls = Vec::new();
        for (i, param) in fun.params.iter().enumerate() {
            param_decls.push(format!("i64 %arg{}", i));
        }
        // Bind parameters to allocas (needed for TCO updates and captures).
        let mut param_slots = Vec::new();
        for (i, param) in fun.params.iter().enumerate() {
            let slot = self.alloca_slot(param.ty);
            self.store(&slot, &format!("%arg{}", i));
            self.bind(&param.name, slot.clone(), param.ty);
            param_slots.push((slot, param.ty));
        }

        let ret_is_io = matches!(self.ir.types.get(fun.ret), Type::Io(_));
        let name = self.fun_name(fun.id);
        if !ret_is_io {
            // Self-tail-recursion becomes a loop (mirrors the JS backend's
            // `while (true)` transform).
            let loop_l = self.new_label("tco_loop");
            self.loop_label = Some(loop_l.clone());
            self.tail_param_slots = param_slots.clone();
            self.emit(format!("br label %{}", loop_l));
            self.switch(&loop_l);
            let mut diverges = false;
            self.tail_code(fun.body, fun.id, &param_slots, &mut diverges)?;
            if !diverges {
                self.terminate_with_ret0();
            }
        } else {
            let val = self.expr(fun.body)?;
            if !self.current_terminated() {
                self.emit(format!("ret i64 {}", val));
            }
        }
        Ok(self.assemble(&name, &param_decls, "i64"))
    }

    /// Emit `id` in tail position. Sets `diverges` when the path cannot fall
    /// through (a self tail call jumps to the loop header, or a trap).
    fn tail_code(
        &mut self,
        id: ExprId,
        self_def: DefId,
        params: &[(String, TypeId)],
        diverges: &mut bool,
    ) -> Result<()> {
        let expr = self.ir.hir.expr(id).clone();
        match &expr.kind {
            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let c = self.expr(*cond)?;
                let t = self.truthy(&c);
                let then_l = self.new_label("tco_then");
                let else_l = self.new_label("tco_else");
                self.emit(format!("br i1 {}, label %{}, label %{}", t, then_l, else_l));
                self.switch(&then_l);
                let mut d1 = false;
                self.tail_code(*then_branch, self_def, params, &mut d1)?;
                if !d1 {
                    self.terminate_with_ret0();
                }
                self.switch(&else_l);
                let mut d2 = false;
                match else_branch {
                    Some(e) => self.tail_code(*e, self_def, params, &mut d2)?,
                    None => {
                        if !self.current_terminated() {
                            self.emit("ret i64 6".to_string());
                        }
                    }
                }
                if !d2 {
                    self.terminate_with_ret0();
                }
                *diverges = d1 && d2;
                Ok(())
            }
            ExprKind::Block { stmts, value } => {
                self.scopes.push(HashMap::new());
                let r = (|| -> Result<()> {
                    for st in stmts {
                        self.stmt(*st)?;
                    }
                    match value {
                        Some(v) => self.tail_code(*v, self_def, params, diverges),
                        None => {
                            if !self.current_terminated() {
                                self.emit("ret i64 6".to_string());
                            }
                            Ok(())
                        }
                    }
                })();
                self.scopes.pop();
                r
            }
            ExprKind::When { scrutinee, arms } => {
                let slot = Slot { ptr: self.alloca_slot(expr.ty), ty: expr.ty };
                let sv = self.expr(*scrutinee)?;
                self.store(&slot.ptr, &sv);
                let mut all_div = true;
                let merge_l = self.new_label("tco_when_merge");
                let fail_l = self.new_label("tco_when_fail");
                let mut test_labels = Vec::new();
                let mut body_labels = Vec::new();
                for _ in arms {
                    test_labels.push(self.new_label("tco_test"));
                    body_labels.push(self.new_label("tco_body"));
                }
                for i in 0..arms.len() {
                    if i > 0 {
                        self.switch(&test_labels[i]);
                    }
                    let cond = self.pattern_test(&arms[i].pattern, &slot)?;
                    let next = if i + 1 < arms.len() {
                        test_labels[i + 1].clone()
                    } else {
                        fail_l.clone()
                    };
                    self.emit(format!(
                        "br i1 {}, label %{}, label %{}",
                        cond, body_labels[i], next
                    ));
                    self.switch(&body_labels[i]);
                    self.scopes.push(HashMap::new());
                    let arm_result = (|| -> Result<bool> {
                        self.bind_pattern(&arms[i].pattern, &slot)?;
                        if let Some(g) = arms[i].guard {
                            let gv = self.expr(g)?;
                            let gt = self.truthy(&gv);
                            let ok_l = self.new_label("tco_guard_ok");
                            self.emit(format!(
                                "br i1 {}, label %{}, label %{}",
                                gt, ok_l, next
                            ));
                            self.switch(&ok_l);
                        }
                        let mut d = false;
                        self.tail_code(arms[i].body, self_def, params, &mut d)?;
                        if !d {
                            self.terminate_with_ret0();
                        }
                        Ok(d)
                    })();
                    self.scopes.pop();
                    let d = arm_result?;
                    all_div = all_div && d;
                }
                self.switch(&fail_l);
                self.emit("call void @rt_match_fail()".to_string());
                self.emit("unreachable".to_string());
                let merge_used = !all_div;
                if merge_used {
                    self.switch(&merge_l);
                    self.emit("br label %tco_when_merge_dead".to_string());
                    // dead block; nothing references it
                    self.blocks.push((
                        "tco_when_merge_dead".to_string(),
                        vec!["ret i64 0".to_string()],
                    ));
                }
                *diverges = all_div;
                Ok(())
            }
            ExprKind::Call {
                callee: Callee::Def(def),
                args,
            } if *def == self_def && args.len() == params.len() => {
                // Evaluate all arguments before overwriting any parameter.
                let mut vals = Vec::new();
                for a in args {
                    vals.push(self.expr(*a)?);
                }
                for (i, v) in vals.iter().enumerate() {
                    self.store(&params[i].0, v);
                }
                let loop_l = self
                    .loop_label
                    .clone()
                    .ok_or_else(|| anyhow!("tail call outside loop in `{}`", self.cur_name))?;
                self.emit(format!("br label %{}", loop_l));
                *diverges = true;
                Ok(())
            }
            _ => {
                let v = self.expr(id)?;
                if !self.current_terminated() {
                    self.emit(format!("ret i64 {}", v));
                }
                *diverges = true;
                Ok(())
            }
        }
    }

    fn stmt(&mut self, id: ExprId) -> Result<()> {
        let expr = self.ir.hir.expr(id).clone();
        match &expr.kind {
            ExprKind::VarDecl { name, value } => {
                let v = self.expr(*value)?;
                let ty = expr.ty;
                let slot = self.alloca_slot(ty);
                self.store(&slot, &v);
                self.bind(name, slot.clone(), ty);
                // Patch closures that captured this binding before it existed.
                let pending: Vec<(String, i64)> = self
                    .pending_captures
                    .iter()
                    .filter(|(n, _, _)| n == name)
                    .map(|(_, o, i)| (o.clone(), *i))
                    .collect();
                for (obj, idx) in pending {
                    let sv = self.load(&slot);
                    self.store_word(&obj, idx, &sv);
                }
                Ok(())
            }
            _ => {
                let _ = self.expr(id)?;
                Ok(())
            }
        }
    }

    // -- calls -------------------------------------------------------------

    fn call_def(&mut self, def: DefId, args: &[String]) -> Result<String> {
        let fun = *self
            .funs
            .get(&def)
            .ok_or_else(|| anyhow!("call to unknown DefId({})", def.0))?;
        if fun.kind == FunKind::Theorem {
            return Ok("6".to_string());
        }
        if fun.kind == FunKind::Root {
            let name = self.ir.symbols.get(def).mangled.clone();
            let short = name.strip_prefix("stdlib_").unwrap_or(&name).to_string();
            return self.root_call(&short, args, fun.ret);
        }
        let name = self.fun_name(def);
        Ok(self.call("i64", &name, args))
    }

    fn truthy(&mut self, v: &str) -> String {
        let t = self.call("", "rt_truthy", &[v.to_string()]);
        let c = self.fresh();
        self.emit(format!("{} = icmp ne i64 {}, 0", c, t));
        c
    }

    // -- patterns ----------------------------------------------------------

    fn pattern_test(&mut self, pattern: &Pattern, slot: &Slot) -> Result<String> {
        let v = self.load(&slot.ptr);
        Ok(match pattern {
            Pattern::Wild | Pattern::Bind(_) => "true".to_string(),
            Pattern::Ctor(def) => {
                let tag = self.struct_tags.get(def).copied().unwrap_or(0);
                let t = self.call("", "rt_is_struct_tag", &[v, tag.to_string()]);
                let c = self.fresh();
                self.emit(format!("{} = icmp ne i64 {}, 0", c, t));
                c
            }
            Pattern::Is { def, .. } => {
                let tag = self.struct_tags.get(def).copied().unwrap_or(0);
                let t = self.call("", "rt_is_struct_tag", &[v, tag.to_string()]);
                let c = self.fresh();
                self.emit(format!("{} = icmp ne i64 {}, 0", c, t));
                c
            }
            Pattern::LitNat(n) => {
                let lit = self.int_word(*n as i64);
                let c = self.fresh();
                self.emit(format!("{} = icmp eq i64 {}, {}", c, v, lit));
                c
            }
            Pattern::LitBool(b) => {
                let lit = if *b { 5 } else { 4 };
                let c = self.fresh();
                self.emit(format!("{} = icmp eq i64 {}, {}", c, v, lit));
                c
            }
            Pattern::LitStr(s) => {
                let lit = self.str_word(s);
                let t = self.call("", "rt_str_eq", &[v, lit]);
                let c = self.fresh();
                self.emit(format!("{} = icmp eq i64 {}, 5", c, t));
                c
            }
            Pattern::IsType(ty) => {
                let t = self.type_test(&v, *ty)?;
                let c = self.fresh();
                self.emit(format!("{} = icmp ne i64 {}, 0", c, t));
                c
            }
            Pattern::Tuple { bindings } => {
                let t = self.call(
                    "",
                    "rt_is_tuple",
                    &[v, bindings.len().to_string()],
                );
                let c = self.fresh();
                self.emit(format!("{} = icmp ne i64 {}, 0", c, t));
                c
            }
        })
    }

    fn bind_pattern(&mut self, pattern: &Pattern, slot: &Slot) -> Result<()> {
        let v = self.load(&slot.ptr);
        match pattern {
            Pattern::Bind(name) => {
                let s = self.alloca_slot(slot.ty);
                self.store(&s, &v);
                self.bind(name, s, slot.ty);
            }
            Pattern::Is { def, bindings } => {
                for (i, b) in bindings.iter().enumerate() {
                    if b.name == "_" {
                        continue;
                    }
                    let fv = self.load_field(&v, i as i64);
                    let s = self.alloca_slot(b.ty);
                    self.store(&s, &fv);
                    self.bind(&b.name, s, b.ty);
                }
                let _ = def;
            }
            Pattern::Tuple { bindings } => {
                for (i, b) in bindings.iter().enumerate() {
                    if b.name == "_" {
                        continue;
                    }
                    let fv = self.call("", "rt_tuple_get", &[v.clone(), i.to_string()]);
                    let s = self.alloca_slot(b.ty);
                    self.store(&s, &fv);
                    self.bind(&b.name, s, b.ty);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn load_field(&mut self, obj: &str, index: i64) -> String {
        let i = index + 1;
        self.call("", "rt_load_word", &[obj.to_string(), i.to_string()])
    }

    // -- runtime type tests ------------------------------------------------

    fn type_test(&mut self, v: &str, ty: TypeId) -> Result<String> {
        // Returns an i64 0/1.
        let ty = self.expand_alias(ty);
        match self.ir.types.get(ty).clone() {
            Type::Prim(p) => Ok(match p {
                Prim::Nat => self.call("", "rt_is_nat", &[v.to_string()]),
                Prim::Int => self.call("", "rt_is_int_ty", &[v.to_string()]),
                Prim::Rat => self.call("", "rt_is_rat_ty", &[v.to_string()]),
                Prim::Str => self.call("", "rt_is_str", &[v.to_string()]),
                Prim::Bool => self.call("", "rt_is_bool", &[v.to_string()]),
                Prim::Null => self.call("", "rt_is_null_ty", &[v.to_string()]),
                Prim::Any => "1".to_string(),
                Prim::Nothing => "0".to_string(),
            }),
            Type::Named { def, .. } => {
                if let Some(_st) = self.ir.types.struct_def(def) {
                    let tag = self.struct_tags.get(&def).copied().unwrap_or(0);
                    Ok(self.call("", "rt_is_struct_tag", &[v.to_string(), tag.to_string()]))
                } else if let Some(td) = self.ir.types.trait_def(def).cloned() {
                    let members = trait_members(self.ir, td.id);
                    let base = self.call("", "rt_is_trait", &[v.to_string()]);
                    let mut acc = base;
                    for i in 0..members.len() {
                        let has = self.call(
                            "",
                            "rt_trait_has",
                            &[v.to_string(), i.to_string()],
                        );
                        let t = self.fresh();
                        self.emit(format!("{} = and i64 {}, {}", t, acc, has));
                        acc = t;
                    }
                    Ok(acc)
                } else if let Some(members) = union_members(self.ir, ty, &Subst::new()) {
                    let mut acc: Option<String> = None;
                    for m in members {
                        let t = self.type_test(v, m)?;
                        acc = Some(match acc {
                            None => t,
                            Some(prev) => {
                                let o = self.fresh();
                                self.emit(format!("{} = or i64 {}, {}", o, prev, t));
                                o
                            }
                        });
                    }
                    Ok(acc.unwrap_or_else(|| "0".to_string()))
                } else {
                    Ok("1".to_string())
                }
            }
            Type::Union(members) => {
                let mut acc: Option<String> = None;
                for m in members {
                    let t = self.type_test(v, m)?;
                    acc = Some(match acc {
                        None => t,
                        Some(prev) => {
                            let o = self.fresh();
                            self.emit(format!("{} = or i64 {}, {}", o, prev, t));
                            o
                        }
                    });
                }
                Ok(acc.unwrap_or_else(|| "0".to_string()))
            }
            Type::Tuple(items) => {
                let mut acc = self.call(
                    "",
                    "rt_is_tuple",
                    &[v.to_string(), items.len().to_string()],
                );
                for (i, item) in items.iter().enumerate() {
                    let elem = self.call("", "rt_tuple_get", &[v.to_string(), i.to_string()]);
                    let t = self.type_test(&elem, *item)?;
                    let o = self.fresh();
                    self.emit(format!("{} = and i64 {}, {}", o, acc, t));
                    acc = o;
                }
                Ok(acc)
            }
            Type::Io(_) | Type::Fun { .. } => Ok(self.call("", "rt_is_fun", &[v.to_string()])),
            Type::Contract { base, .. } => self.type_test(v, base),
            _ => Ok("1".to_string()),
        }
    }

    fn expand_alias(&self, ty: TypeId) -> TypeId {
        match self.ir.types.get(ty) {
            Type::Named { def, args } => {
                if let Some(target) = self.aliases.get(&ty) {
                    let mut subst = Subst::new();
                    for (i, a) in args.iter().enumerate() {
                        subst.insert(i as u32, *a);
                    }
                    return resolve(self.ir, *target, &subst);
                }
                ty
            }
            _ => ty,
        }
    }

    // -- expressions -------------------------------------------------------

    fn expr(&mut self, id: ExprId) -> Result<String> {
        let expr = self.ir.hir.expr(id).clone();
        Ok(match &expr.kind {
            ExprKind::Nat(n) => {
                if *n > 1152921504606846975 {
                    bail!(
                        "Nat literal {} exceeds the LLVM backend's 61-bit integer range in `{}`",
                        n,
                        self.cur_name
                    );
                }
                ((*n) << 3).to_string()
            }
            ExprKind::Bool(b) => if *b { "5" } else { "4" }.to_string(),
            ExprKind::Null => "6".to_string(),
            ExprKind::Str(s) => self.str_word(s),
            ExprKind::Rat(s) => {
                let lit = self.str_word(s);
                self.call("", "rt_rat_from_decimal", &[lit])
            }
            ExprKind::Var(name) => {
                let slot = self.lookup(name)?;
                self.load(&slot.ptr)
            }
            ExprKind::Axiom { .. }
            | ExprKind::Prove { .. }
            | ExprKind::Assert { .. }
            | ExprKind::Strategy { .. }
            | ExprKind::ProofIf { .. }
            | ExprKind::ProofWhen { .. } => "6".to_string(),
            ExprKind::Tuple(items) => {
                let mut vals = Vec::new();
                for item in items {
                    vals.push(self.expr(*item)?);
                }
                self.make_tuple(&vals)
            }
            ExprKind::TupleIndex { value, index } => {
                let v = self.expr(*value)?;
                self.call("", "rt_tuple_get", &[v, index.to_string()])
            }
            ExprKind::Struct { def, args } => {
                let mut vals = Vec::new();
                for a in args {
                    vals.push(self.expr(*a)?);
                }
                self.make_struct(*def, &vals)
            }
            ExprKind::Field { receiver, name } => {
                let v = self.expr(*receiver)?;
                let rcat = self.cat_of(*receiver);
                match rcat {
                    Cat::Struct(def) => {
                        let idx = self
                            .ir
                            .types
                            .struct_def(def)
                            .and_then(|st| st.fields.iter().position(|f| &f.name == name))
                            .ok_or_else(|| {
                                anyhow!(
                                    "field `{}` not found on struct in `{}`",
                                    name,
                                    self.cur_name
                                )
                            })?;
                        self.load_field(&v, idx as i64)
                    }
                    _ => {
                        // Resolve dynamically by field name: the value may be
                        // any union member or an erased generic.
                        let fid = self.field_id(name);
                        self.dynamic_field(&v, fid)
                    }
                }
            }
            ExprKind::IsType { value, ty } => {
                let v = self.expr(*value)?;
                let raw = self.type_test(&v, *ty)?;
                // type_test works in 0/1 internally; the language value is Bool.
                self.call("", "rt_bool_word", &[raw])
            }
            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let slot = self.alloca_slot(expr.ty);
                let c = self.expr(*cond)?;
                let truth = self.truthy(&c);
                let then_l = self.new_label("if_then");
                let else_l = self.new_label("if_else");
                let merge_l = self.new_label("if_merge");
                self.emit(format!(
                    "br i1 {}, label %{}, label %{}",
                    truth, then_l, else_l
                ));
                self.switch(&then_l);
                let tv = self.expr(*then_branch)?;
                self.store(&slot, &tv);
                self.emit(format!("br label %{}", merge_l));
                self.switch(&else_l);
                match else_branch {
                    Some(e) => {
                        let ev = self.expr(*e)?;
                        self.store(&slot, &ev);
                    }
                    None => self.store(&slot, "6"),
                }
                self.emit(format!("br label %{}", merge_l));
                self.switch(&merge_l);
                self.load(&slot)
            }
            ExprKind::BinOp { op, lhs, rhs } => self.binop(*op, *lhs, *rhs, expr.ty)?,
            ExprKind::Call { callee, args } => {
                let mut vals = Vec::new();
                for a in args {
                    vals.push(self.expr(*a)?);
                }
                match callee {
                    Callee::Builtin(name) => self.builtin_call(name, &vals)?,
                    Callee::Root(name) => self.root_call(name, &vals, expr.ty)?,
                    Callee::Def(def) => self.call_def(*def, &vals)?,
                }
            }
            ExprKind::MethodCall {
                receiver,
                args,
                resolution,
                ..
            } => {
                let recv = self.expr(*receiver)?;
                let mut vals = Vec::new();
                for a in args {
                    vals.push(self.expr(*a)?);
                }
                match resolution {
                    MethodResolution::Extension(def) => {
                        let mut all = vec![recv];
                        all.extend(vals);
                        self.call_def(*def, &all)?
                    }
                    MethodResolution::Trait(trait_def) => {
                        // receiver.__dict.method(receiver.__value, args...)
                        let dict = self.call("", "rt_load_word", &[recv.clone(), "2".into()]);
                        let method = self.ir.hir.expr(id).clone();
                        let mname = match &method.kind {
                            ExprKind::MethodCall { method, .. } => method.clone(),
                            _ => unreachable!(),
                        };
                        let selfv = self.call("", "rt_load_word", &[recv.clone(), "1".into()]);
                        self.dispatch_dict(*trait_def, dict, &mname, &selfv, &vals)?
                    }
                }
            }
            ExprKind::Apply { func, args } => {
                let mut vals = Vec::new();
                for a in args {
                    vals.push(self.expr(*a)?);
                }
                let f = self.expr(*func)?;
                self.apply_closure(&f, &vals)?
            }
            ExprKind::Lambda { params, body } => self.make_lambda(params, *body)?,
            ExprKind::FunRef { def, .. } => self.make_funref(*def)?,
            ExprKind::Then { first, rest } => {
                let fexpr = self.ir.hir.expr(*first).clone();
                match &fexpr.kind {
                    ExprKind::VarDecl { name, value } => {
                        // `var x = <expr>; rest` in a do chain binds `x` for
                        // the rest, so the rest must be generated lazily as a
                        // continuation (mirrors the JS backend's Part::BindVar).
                        let v = self.expr(*value)?;
                        let action = if matches!(
                            self.ir.types.get(self.ir.hir.expr(*value).ty),
                            Type::Io(_)
                        ) {
                            v
                        } else {
                            self.make_io(1, &["rt_io_pure".to_string()], &[v])
                        };
                        let clo = self.make_rest_closure(name, *rest)?;
                        self.make_io(2, &["rt_io_bind".to_string()], &[action, clo])
                    }
                    _ => {
                        let f = self.expr(*first)?;
                        let r = self.expr(*rest)?;
                        self.make_io(2, &["rt_io_then".to_string()], &[f, r])
                    }
                }
            }
            ExprKind::Pure { value } => {
                let v = self.expr(*value)?;
                self.make_io(2, &["rt_io_pure".to_string()], &[v])
            }
            ExprKind::Bind { action, param, rest } => {
                let a = self.expr(*action)?;
                let clo = self.make_rest_closure(param, *rest)?;
                self.make_io(2, &["rt_io_bind".to_string()], &[a, clo])
            }
            ExprKind::Inst { value } => self.expr(*value)?,
            ExprKind::With {
                receiver,
                body,
                returns_receiver,
            } => {
                let rv = self.expr(*receiver)?;
                self.scopes.push(HashMap::new());
                let ty = self.ir.hir.expr(*receiver).ty;
                let s = self.alloca_slot(ty);
                self.store(&s, &rv);
                self.bind("self", s, ty);
                let r = self.expr(*body);
                self.scopes.pop();
                let bv = r?;
                if *returns_receiver {
                    rv
                } else {
                    bv
                }
            }
            ExprKind::Block { stmts, value } => {
                self.scopes.push(HashMap::new());
                let mut result: Result<String> = Ok("6".to_string());
                for st in stmts {
                    if let Err(e) = self.stmt(*st) {
                        result = Err(e);
                        break;
                    }
                }
                let result = match result {
                    Ok(_) => match value {
                        Some(v) => self.expr(*v),
                        None => Ok("6".to_string()),
                    },
                    Err(e) => Err(e),
                };
                self.scopes.pop();
                result?
            }
            ExprKind::VarDecl { value, .. } => {
                let v = self.expr(*value)?;
                v
            }
            ExprKind::When { scrutinee, arms } => self.when(*scrutinee, arms)?,
            ExprKind::ToTrait {
                value,
                trait_def,
                extensions,
            } => {
                let v = self.expr(*value)?;
                let dict = self.make_dict(*trait_def, extensions)?;
                self.make_word_struct(6000000, &[v, dict])
            }
            ExprKind::TraitDict { value } => {
                let v = self.expr(*value)?;
                self.call("", "rt_load_word", &[v, "2".into()])
            }
            ExprKind::DictLit {
                trait_def,
                extensions,
            } => self.make_dict(*trait_def, extensions)?,
            ExprKind::DictCall { dict, method, args } => {
                let dv = {
                    let slot = self.lookup(dict)?;
                    self.load(&slot.ptr)
                };
                let mut vals = Vec::new();
                for a in args {
                    vals.push(self.expr(*a)?);
                }
                let trait_def = self.dict_trait_of(dict);
                let trait_def = trait_def.ok_or_else(|| {
                    anyhow!(
                        "cannot determine the trait of dictionary `{}` in `{}`",
                        dict,
                        self.cur_name
                    )
                })?;
                let idx = trait_member_index(self.ir, trait_def, method).ok_or_else(|| {
                    anyhow!(
                        "trait member `{}` not found for dictionary `{}` in `{}`",
                        method,
                        dict,
                        self.cur_name
                    )
                })?;
                let f = self.call("", "rt_load_word", &[dv.clone(), (idx as i64 + 1).to_string()]);
                let selfv = vals
                    .first()
                    .cloned()
                    .ok_or_else(|| anyhow!("dictionary call `{}` has no self argument", dict))?;
                let rest: Vec<String> = vals[1..].to_vec();
                let r = self.call_indirect(&f, &selfv, &rest);
                r
            }
        })
    }

    fn cat_of(&self, id: ExprId) -> Cat {
        categorize(self.ir, self.ir.hir.expr(id).ty, &self.subst_any())
    }

    fn dict_trait_of(&self, name: &str) -> Option<DefId> {
        for scope in self.scopes.iter().rev() {
            if let Some(slot) = scope.get(name) {
                if let Type::Dict(def) = self.ir.types.get(slot.ty) {
                    return Some(*def);
                }
            }
        }
        None
    }

    fn dynamic_field(&mut self, v: &str, fid: i64) -> String {
        // switch on the runtime struct kind
        let kind = self.call("", "rt_kind_if_struct", &[v.to_string()]);
        let result = self.alloca_slot(TypeId(6));
        let merge = self.new_label("field_merge");
        let mut cases = Vec::new();
        for (def, tag) in self.struct_tags.clone() {
            if let Some(st) = self.ir.types.struct_def(def) {
                if let Some(idx) = st.fields.iter().position(|f| {
                    self.field_ids.get(&f.name).copied() == Some(fid)
                }) {
                    cases.push((tag, idx));
                }
            }
        }
        let mut labels = Vec::new();
        for _ in &cases {
            labels.push(self.new_label("field_case"));
        }
        let mut arms = Vec::new();
        for ((tag, _), label) in cases.iter().zip(labels.iter()) {
            arms.push(format!("i64 {}, label %{}", tag, label));
        }
        let default_l = self.new_label("field_fail");
        self.emit(format!(
            "switch i64 {}, label %{} [ {} ]",
            kind,
            default_l,
            arms.join(" ")
        ));
        for ((_, idx), label) in cases.iter().zip(labels.iter()) {
            self.switch(label);
            let fv = self.load_field(v, *idx as i64);
            self.store(&result, &fv);
            self.emit(format!("br label %{}", merge));
        }
        self.switch(&default_l);
        self.emit("call void @rt_match_fail()".to_string());
        self.emit("unreachable".to_string());
        self.switch(&merge);
        self.load(&result)
    }

    fn when(&mut self, scrutinee: ExprId, arms: &[subl_ir::Arm]) -> Result<String> {
        let scrutinee_expr = self.ir.hir.expr(scrutinee).clone();
        let slot = Slot {
            ptr: self.alloca_slot(scrutinee_expr.ty),
            ty: scrutinee_expr.ty,
        };
        let sv = self.expr(scrutinee)?;
        self.store(&slot.ptr, &sv);
        let result_slot = self.alloca_slot(self.ir.hir.expr(scrutinee).ty);

        let merge_l = self.new_label("when_merge");
        let fail_l = self.new_label("when_fail");
        let mut test_labels = Vec::new();
        let mut body_labels = Vec::new();
        for _ in arms {
            test_labels.push(self.new_label("when_test"));
            body_labels.push(self.new_label("when_body"));
        }

        for i in 0..arms.len() {
            if i > 0 {
                self.switch(&test_labels[i]);
            }
            let cond = self.pattern_test(&arms[i].pattern, &slot)?;
            let next = if i + 1 < arms.len() {
                test_labels[i + 1].clone()
            } else {
                fail_l.clone()
            };
            self.emit(format!(
                "br i1 {}, label %{}, label %{}",
                cond, body_labels[i], next
            ));

            self.switch(&body_labels[i]);
            self.scopes.push(HashMap::new());
            let arm_result = (|| -> Result<String> {
                self.bind_pattern(&arms[i].pattern, &slot)?;
                if let Some(g) = arms[i].guard {
                    let gv = self.expr(g)?;
                    let gt = self.truthy(&gv);
                    let ok_l = self.new_label("when_guard_ok");
                    self.emit(format!("br i1 {}, label %{}, label %{}", gt, ok_l, next));
                    self.switch(&ok_l);
                }
                self.expr(arms[i].body)
            })();
            self.scopes.pop();
            let bv = arm_result?;
            self.store(&result_slot, &bv);
            self.emit(format!("br label %{}", merge_l));
        }

        self.switch(&fail_l);
        self.emit("call void @rt_match_fail()".to_string());
        self.emit("unreachable".to_string());
        self.switch(&merge_l);
        Ok(self.load(&result_slot))
    }

    fn binop(&mut self, op: BinOp, lhs: ExprId, rhs: ExprId, result_ty: TypeId) -> Result<String> {
        match op {
            BinOp::And | BinOp::Or => {
                let slot = self.alloca_slot(result_ty);
                let l = self.expr(lhs)?;
                let lt = self.truthy(&l);
                let rhs_l = self.new_label("sc_rhs");
                let done_l = self.new_label("sc_done");
                if op == BinOp::And {
                    self.store(&slot, &l);
                    self.emit(format!("br i1 {}, label %{}, label %{}", lt, rhs_l, done_l));
                } else {
                    self.store(&slot, &l);
                    self.emit(format!("br i1 {}, label %{}, label %{}", lt, done_l, rhs_l));
                }
                self.switch(&rhs_l);
                let r = self.expr(rhs)?;
                self.store(&slot, &r);
                self.emit(format!("br label %{}", done_l));
                self.switch(&done_l);
                Ok(self.load(&slot))
            }
            BinOp::Eq
            | BinOp::Ne
            | BinOp::Lt
            | BinOp::Le
            | BinOp::Gt
            | BinOp::Ge => {
                let l = self.expr(lhs)?;
                let r = self.expr(rhs)?;
                let f = match op {
                    BinOp::Eq => "rt_num_eq",
                    BinOp::Ne => "rt_num_ne",
                    BinOp::Lt => "rt_num_lt",
                    BinOp::Le => "rt_num_le",
                    BinOp::Gt => "rt_num_gt",
                    _ => "rt_num_ge",
                };
                Ok(self.call("", f, &[l, r]))
            }
            BinOp::Add | BinOp::Sub | BinOp::Mul => {
                let l = self.expr(lhs)?;
                let r = self.expr(rhs)?;
                let f = match op {
                    BinOp::Add => "rt_num_add",
                    BinOp::Sub => "rt_num_sub",
                    _ => "rt_num_mul",
                };
                Ok(self.call("", f, &[l, r]))
            }
            BinOp::Div => {
                let l = self.expr(lhs)?;
                let r = self.expr(rhs)?;
                let is_rat = matches!(self.rat_type(result_ty), true);
                let f = if is_rat { "rt_num_ratdiv" } else { "rt_num_div" };
                Ok(self.call("", f, &[l, r]))
            }
            BinOp::Mod => {
                let l = self.expr(lhs)?;
                let r = self.expr(rhs)?;
                Ok(self.call("", "rt_num_mod", &[l, r]))
            }
        }
    }

    fn rat_type(&self, ty: TypeId) -> bool {
        match self.ir.types.get(ty) {
            Type::Prim(Prim::Rat) => true,
            Type::Union(members) => members.iter().any(|m| self.rat_type(*m)),
            Type::Contract { base, .. } => self.rat_type(*base),
            _ => false,
        }
    }

    // -- closures ----------------------------------------------------------

    fn make_lambda(&mut self, params: &[subl_ir::Param], body: ExprId) -> Result<String> {
        let mut bound: HashSet<String> = HashSet::new();
        for p in params {
            bound.insert(p.name.clone());
        }
        let mut captures: Vec<(String, TypeId)> = Vec::new();
        self.collect_free(body, &mut bound, &mut captures);
        self.lambda_id += 1;
        let ll_name = format!("subl_lam_{}", self.lambda_id);
        self.lambda_queue.push_back(LambdaJob {
            ll_name: ll_name.clone(),
            params: params.iter().map(|p| (p.name.clone(), p.ty)).collect(),
            body,
            captures: captures.clone(),
            outer_name: self.cur_name.clone(),
        });
        self.make_closure_obj(&ll_name, &captures)
    }

    fn make_closure_obj(&mut self, ll_name: &str, captures: &[(String, TypeId)]) -> Result<String> {
        let n = captures.len() as i64;
        // Layout: [kind, ncap, fnptr, capture0..]
        let obj = self.alloc_words(3 + n);
        self.store_word(&obj, 0, "5000001");
        self.store_word(&obj, 1, &n.to_string());
        let fp = self.fresh();
        self.emit(format!("{} = ptrtoint ptr @{} to i64", fp, ll_name));
        self.store_word(&obj, 2, &fp);
        for (i, (name, _)) in captures.iter().enumerate() {
            let idx = i as i64 + 3;
            match self.lookup_opt(name) {
                Some(slot) => {
                    let v = self.load(&slot.ptr);
                    self.store_word(&obj, idx, &v);
                }
                None => {
                    // Not in scope yet: a recursive local function referring
                    // to itself (or to a sibling declared later). Reserve the
                    // slot and patch it once the binding is initialised.
                    self.store_word(&obj, idx, "0");
                    self.pending_captures.push((name.clone(), obj.clone(), idx));
                }
            }
        }
        // rc header after the captures.
        self.store_word(&obj, 3 + n, "1");
        let t = self.fresh();
        self.emit(format!("{} = or i64 {}, 2", t, obj));
        Ok(t)
    }

    fn make_funref(&mut self, def: DefId) -> Result<String> {
        let fun = *self
            .funs
            .get(&def)
            .ok_or_else(|| anyhow!("function value for unknown DefId({})", def.0))?;
        if fun.kind == FunKind::Root {
            // A root as a value: wrap the root call in a lambda-like thunk.
            self.lambda_id += 1;
            let ll_name = format!("subl_lam_{}", self.lambda_id);
            let params: Vec<(String, TypeId)> = fun
                .params
                .iter()
                .map(|p| (p.name.clone(), p.ty))
                .collect();
            // The root body does not exist in HIR; generate a wrapper body by
            // hand in gen_lambda via a special job is complex, so reject.
            let _ = ll_name;
            let _ = params;
            bail!(
                "@root `{}` used as a first-class function value is not supported in `{}`",
                fun.name,
                self.cur_name
            );
        }
        self.lambda_id += 1;
        let ll_name = format!("subl_lam_ref_{}", self.lambda_id);
        let job = LambdaJob {
            ll_name: ll_name.clone(),
            params: fun
                .params
                .iter()
                .map(|p| (p.name.clone(), p.ty))
                .collect(),
            body: fun.body,
            captures: Vec::new(),
            outer_name: self.cur_name.clone(),
        };
        self.lambda_queue.push_back(job);
        self.make_closure_obj(&ll_name, &[])
    }

    fn collect_free(&self, id: ExprId, bound: &mut HashSet<String>, out: &mut Vec<(String, TypeId)>) {
        let expr = self.ir.hir.expr(id);
        match &expr.kind {
            ExprKind::Var(name) => {
                if !bound.contains(name) && !out.iter().any(|(n, _)| n == name) {
                    // The frontend guarantees the name is bound somewhere in
                    // the lexical scope: either already in `scopes`, or by a
                    // later VarDecl (recursive local functions), in which
                    // case `make_closure_obj` patches the slot once bound.
                    let ty = self
                        .lookup_opt(name)
                        .map(|slot| slot.ty)
                        .unwrap_or_else(|| expr.ty);
                    out.push((name.clone(), ty));
                }
            }
            ExprKind::VarDecl { name, value } => {
                self.collect_free(*value, bound, out);
                bound.insert(name.clone());
            }
            ExprKind::Block { stmts, value } => {
                let mut local: HashSet<String> = HashSet::new();
                for st in stmts {
                    let se = self.ir.hir.expr(*st);
                    let mut b2 = bound.clone();
                    for l in local.iter() {
                        b2.insert(l.clone());
                    }
                    self.collect_free(*st, &mut b2, out);
                    if let ExprKind::VarDecl { name, .. } = &se.kind {
                        local.insert(name.clone());
                    }
                }
                let mut b3 = bound.clone();
                for l in local.iter() {
                    b3.insert(l.clone());
                }
                if let Some(v) = value {
                    self.collect_free(*v, &mut b3, out);
                }
            }
            ExprKind::Bind { action, param, rest } => {
                self.collect_free(*action, bound, out);
                let mut b2 = bound.clone();
                b2.insert(param.clone());
                self.collect_free(*rest, &mut b2, out);
            }
            ExprKind::Lambda { params, body } => {
                let mut b2 = bound.clone();
                for p in params {
                    b2.insert(p.name.clone());
                }
                self.collect_free(*body, &mut b2, out);
            }
            ExprKind::When { scrutinee, arms } => {
                self.collect_free(*scrutinee, bound, out);
                for arm in arms {
                    let mut b2 = bound.clone();
                    bind_pattern_names(&arm.pattern, &mut b2);
                    if let Some(g) = arm.guard {
                        self.collect_free(g, &mut b2, out);
                    }
                    self.collect_free(arm.body, &mut b2, out);
                }
            }
            ExprKind::With { receiver, body, .. } => {
                self.collect_free(*receiver, bound, out);
                let mut b2 = bound.clone();
                b2.insert("self".to_string());
                self.collect_free(*body, &mut b2, out);
            }
            _ => {
                for kid in child_exprs(&expr.kind) {
                    self.collect_free(kid, bound, out);
                }
            }
        }
    }

    fn lookup_opt(&self, name: &str) -> Option<Slot> {
        for scope in self.scopes.iter().rev() {
            if let Some(slot) = scope.get(name) {
                return Some(slot.clone());
            }
        }
        None
    }

    fn gen_lambda(&mut self, job: &LambdaJob) -> Result<String> {
        let saved_blocks = std::mem::take(&mut self.blocks);
        let saved_cur = self.cur;
        let saved_entry = std::mem::take(&mut self.entry_lines);
        let saved_tmp = self.tmp;
        let saved_blk = self.blk;
        let saved_scopes = std::mem::take(&mut self.scopes);
        let saved_name = std::mem::replace(&mut self.cur_name, job.outer_name.clone());
        let saved_loop = self.loop_label.take();
        let saved_tail = std::mem::take(&mut self.tail_param_slots);
        let saved_pending = std::mem::take(&mut self.pending_captures);

        self.blocks = vec![("entry".to_string(), Vec::new())];
        self.cur = 0;
        self.entry_lines = Vec::new();
        self.tmp = 0;
        self.blk = 0;
        self.scopes = vec![HashMap::new()];

        let result = (|| -> Result<String> {
            let mut params = vec!["ptr %clo".to_string()];
            let mut decls = Vec::new();
            for (i, (name, ty)) in job.params.iter().enumerate() {
                params.push(format!("i64 %a{}", i));
                decls.push((name.clone(), ty, format!("%a{}", i)));
            }
            let clop = self.fresh();
            self.emit(format!("{} = ptrtoint ptr %clo to i64", clop));
            let clow = self.fresh();
            self.emit(format!("{} = and i64 {}, -8", clow, clop));
            for (i, (name, ty)) in job.captures.iter().enumerate() {
                let v = self.fresh();
                let idx = i as i64 + 3;
                self.emit(format!(
                    "{} = call i64 @rt_load_word(i64 {}, i64 {})",
                    v, clow, idx
                ));
                let slot = self.alloca_slot(*ty);
                self.store(&slot, &v);
                self.bind(name, slot, *ty);
            }
            for (name, ty, arg) in decls {
                let slot = self.alloca_slot(*ty);
                self.store(&slot, &arg);
                self.bind(&name, slot, *ty);
            }
            let v = self.expr(job.body)?;
            if !self.current_terminated() {
                self.emit(format!("ret i64 {}", v));
            }
            Ok(self.assemble(&job.ll_name, &params, "i64"))
        })();

        self.blocks = saved_blocks;
        self.cur = saved_cur;
        self.entry_lines = saved_entry;
        self.tmp = saved_tmp;
        self.blk = saved_blk;
        self.scopes = saved_scopes;
        self.cur_name = saved_name;
        self.loop_label = saved_loop;
        self.tail_param_slots = saved_tail;
        self.pending_captures = saved_pending;
        result
    }

    fn make_rest_closure(&mut self, param: &str, rest: ExprId) -> Result<String> {
        // A one-parameter lambda `(param) => rest`, capturing free vars.
        let mut bound: HashSet<String> = HashSet::new();
        bound.insert(param.to_string());
        let mut captures: Vec<(String, TypeId)> = Vec::new();
        self.collect_free(rest, &mut bound, &mut captures);
        self.lambda_id += 1;
        let ll_name = format!("subl_lam_{}", self.lambda_id);
        self.lambda_queue.push_back(LambdaJob {
            ll_name: ll_name.clone(),
            params: vec![(param.to_string(), TypeId(6))],
            body: rest,
            captures: captures.clone(),
            outer_name: self.cur_name.clone(),
        });
        self.make_closure_obj(&ll_name, &captures)
    }

    fn apply_closure(&mut self, f: &str, args: &[String]) -> Result<String> {
        let fp = self.call("", "rt_closure_fn", &[f.to_string()]);
        let p = self.fresh();
        self.emit(format!("{} = inttoptr i64 {} to ptr", p, fp));
        let arg_types: Vec<String> = std::iter::repeat("i64".to_string())
            .take(args.len() + 1)
            .collect();
        let sig = format!("i64 ({})", arg_types.join(", "));
        let t = self.fresh();
        let vals: Vec<String> = args.iter().map(|a| format!("i64 {}", a)).collect();
        if vals.is_empty() {
            self.emit(format!("{} = call {} {}(i64 {})", t, sig, p, f));
        } else {
            self.emit(format!(
                "{} = call {} {}(i64 {}, {})",
                t,
                sig,
                p,
                f,
                vals.join(", ")
            ));
        }
        Ok(t)
    }

    /// Call a function pointer with a uniform `i64` ABI. The first argument is
    /// always the environment word: the closure object for function values,
    /// the receiver for dictionary dispatch.
    fn call_indirect(&mut self, fp: &str, env: &str, args: &[String]) -> String {
        let t = self.fresh();
        let pp = self.fresh();
        self.emit(format!("{} = inttoptr i64 {} to ptr", pp, fp));
        let arg_types: Vec<String> = std::iter::repeat("i64".to_string())
            .take(args.len() + 1)
            .collect();
        let sig = format!("i64 ({})", arg_types.join(", "));
        let mut vals: Vec<String> = vec![format!("i64 {}", env)];
        vals.extend(args.iter().map(|a| format!("i64 {}", a)));
        self.emit(format!("{} = call {} {}({})", t, sig, pp, vals.join(", ")));
        t
    }
    // -- traits ------------------------------------------------------------

    fn make_dict(&mut self, trait_def: DefId, extensions: &[DefId]) -> Result<String> {
        let members = trait_members(self.ir, trait_def);
        let obj = self.alloc_words(1 + members.len() as i64);
        self.store_word(&obj, 0, "6000001");
        for (i, ext) in extensions.iter().enumerate() {
            let fun = self
                .funs
                .get(ext)
                .ok_or_else(|| anyhow!("trait extension DefId({}) not found", ext.0))?;
            if fun.kind == FunKind::Theorem {
                continue;
            }
            let fname = self.fun_name(*ext);
            let fp = self.fresh();
            self.emit(format!("{} = ptrtoint ptr @{} to i64", fp, fname));
            self.store_word(&obj, i as i64 + 1, &fp);
        }
        self.store_word(&obj, members.len() as i64 + 1, "1");
        Ok(obj)
    }

    fn dispatch_dict(
        &mut self,
        trait_def: DefId,
        dict: String,
        method: &str,
        selfv: &str,
        args: &[String],
    ) -> Result<String> {
        // The dictionary layout is the flattened member list of the trait.
        let idx = trait_member_index(self.ir, trait_def, method).ok_or_else(|| {
            anyhow!("trait method `{}` not found in `{}`", method, self.cur_name)
        })?;
        let f = self.call("", "rt_load_word", &[dict.clone(), (idx as i64 + 1).to_string()]);
        Ok(self.call_indirect(&f, selfv, args))
    }

    // -- IO ----------------------------------------------------------------

    fn make_io(&mut self, nenv: i64, run: &[String], env: &[String]) -> String {
        let obj = self.alloc_words(1 + 1 + nenv);
        self.store_word(&obj, 0, "4000001");
        let fp = self.fresh();
        self.emit(format!("{} = ptrtoint ptr @{} to i64", fp, run[0]));
        self.store_word(&obj, 1, &fp);
        for (i, e) in env.iter().enumerate() {
            self.store_word(&obj, i as i64 + 2, e);
        }
        self.store_word(&obj, 2 + nenv, "1");
        obj
    }

    // -- roots -------------------------------------------------------------

    fn root_call(&mut self, name: &str, args: &[String], ret_ty: TypeId) -> Result<String> {
        let a = |i: usize| -> Result<String> {
            args.get(i)
                .cloned()
                .ok_or_else(|| anyhow!("@root `{}` missing argument {}", name, i))
        };
        // Pure roots.
        match name {
            "strConcat" => return Ok(self.call("", "rt_str_concat", &[a(0)?, a(1)?])),
            "strLength" => return Ok(self.call("", "rt_str_length", &[a(0)?])),
            "strCharAt" => return Ok(self.call("", "rt_str_char_at", &[a(0)?, a(1)?])),
            "strUpper" => return Ok(self.call("", "rt_str_upper", &[a(0)?])),
            "absInt" => return Ok(self.call("", "rt_abs_int", &[a(0)?])),
            "powNat" => return Ok(self.call("", "rt_pow_int", &[a(0)?, a(1)?])),
            "minNat" => return Ok(self.call("", "rt_min_int", &[a(0)?, a(1)?])),
            "maxNat" => return Ok(self.call("", "rt_max_int", &[a(0)?, a(1)?])),
            "hostDouble" => return Ok(self.call("", "rt_host_double", &[a(0)?])),
            "jsonGet" => return Ok(self.call("", "rt_json_get", &[a(0)?, a(1)?])),
            "jsonAt" => return Ok(self.call("", "rt_json_at", &[a(0)?, a(1)?])),
            "jsonToStr" => return Ok(a(0)?),
            _ => {}
        }
        // IO roots: build a thunk whose run function is a runtime helper.
        let (run, env): (&str, Vec<String>) = match name {
            "ioPure" => ("rt_io_pure", vec![a(0)?]),
            "ioFail" => ("rt_io_fail", vec![a(0)?]),
            "ioOk" => ("rt_io_ok", vec![a(0)?, self.result_tag(ret_ty, TagRole::Ok)?]),
            "ioResultFail" => (
                "rt_io_result_fail",
                vec![a(0)?, self.result_tag(ret_ty, TagRole::Err)?],
            ),
            "readLine" => ("rt_io_read_line", vec![]),
            "readFile" => ("rt_io_read_file", vec![a(0)?]),
            "writeFile" => ("rt_io_write_file", vec![a(0)?, a(1)?]),
            "readFileResult" => (
                "rt_io_read_file_result",
                vec![
                    a(0)?,
                    self.result_tag(ret_ty, TagRole::Ok)?,
                    self.result_tag(ret_ty, TagRole::Err)?,
                ],
            ),
            "writeFileResult" => (
                "rt_io_write_file_result",
                vec![
                    a(0)?,
                    a(1)?,
                    self.result_tag(ret_ty, TagRole::Ok)?,
                    self.result_tag(ret_ty, TagRole::Err)?,
                ],
            ),
            "now" => ("rt_io_now", vec![]),
            "rand" => ("rt_io_rand", vec![]),
            "ioDelay" => ("rt_io_delay", vec![a(0)?, a(1)?]),
            "ioTimeout" => (
                "rt_io_timeout",
                vec![
                    a(0)?,
                    a(1)?,
                    self.result_tag(ret_ty, TagRole::Ok)?,
                    self.result_tag(ret_ty, TagRole::Err)?,
                ],
            ),
            "ioCancelAfter" => (
                "rt_io_cancel_after",
                vec![
                    a(0)?,
                    a(1)?,
                    self.result_tag(ret_ty, TagRole::Ok)?,
                    self.result_tag(ret_ty, TagRole::Err)?,
                ],
            ),
            "par2Plain" | "par2" | "par2Result" => {
                let pair_tag = self.pair_tag(ret_ty)?;
                (
                    "rt_io_par2",
                    vec![
                        a(0)?,
                        a(1)?,
                        self.result_tag(ret_ty, TagRole::Ok)?,
                        self.result_tag(ret_ty, TagRole::Err)?,
                        pair_tag,
                        if name == "par2" { "1".to_string() } else { "0".to_string() },
                    ],
                )
            }
            "parAll" => (
                "rt_io_par_all",
                vec![
                    a(0)?,
                    self.result_tag(ret_ty, TagRole::Ok)?,
                    self.result_tag(ret_ty, TagRole::Err)?,
                    self.list_tag(ret_ty, TagRole::Nil)?,
                    self.list_tag(ret_ty, TagRole::Cons)?,
                ],
            ),
            "parMap" => (
                "rt_io_par_map",
                vec![
                    a(0)?,
                    a(1)?,
                    self.result_tag(ret_ty, TagRole::Ok)?,
                    self.result_tag(ret_ty, TagRole::Err)?,
                    self.list_tag(ret_ty, TagRole::Nil)?,
                    self.list_tag(ret_ty, TagRole::Cons)?,
                ],
            ),
            "ioScope" => ("rt_io_scope", vec![a(0)?]),
            "ioFinally" => ("rt_io_finally", vec![a(0)?, a(1)?]),
            "race2" => (
                "rt_io_race2",
                vec![
                    a(0)?,
                    a(1)?,
                    self.result_tag(ret_ty, TagRole::Ok)?,
                    self.result_tag(ret_ty, TagRole::Err)?,
                ],
            ),
            "raceAll" => (
                "rt_io_race_all",
                vec![
                    a(0)?,
                    self.result_tag(ret_ty, TagRole::Ok)?,
                    self.result_tag(ret_ty, TagRole::Err)?,
                    self.list_tag(ret_ty, TagRole::Nil)?,
                    self.list_tag(ret_ty, TagRole::Cons)?,
                ],
            ),
            "openRead" => (
                "rt_io_open_read",
                vec![
                    a(0)?,
                    self.result_tag(ret_ty, TagRole::Ok)?,
                    self.result_tag(ret_ty, TagRole::Err)?,
                    self.stream_tag(ret_ty)?,
                ],
            ),
            "openWrite" => (
                "rt_io_open_write",
                vec![
                    a(0)?,
                    self.result_tag(ret_ty, TagRole::Ok)?,
                    self.result_tag(ret_ty, TagRole::Err)?,
                    self.stream_tag(ret_ty)?,
                ],
            ),
            "openStdin" => (
                "rt_io_open_stdin",
                vec![
                    self.result_tag(ret_ty, TagRole::Ok)?,
                    self.result_tag(ret_ty, TagRole::Err)?,
                    self.stream_tag(ret_ty)?,
                ],
            ),
            "readChunk" => (
                "rt_io_read_chunk",
                vec![
                    a(0)?,
                    a(1)?,
                    self.result_tag(ret_ty, TagRole::Ok)?,
                    self.result_tag(ret_ty, TagRole::Err)?,
                    self.chunk_tag(ret_ty)?,
                ],
            ),
            "writeChunk" => (
                "rt_io_write_chunk",
                vec![
                    a(0)?,
                    a(1)?,
                    self.result_tag(ret_ty, TagRole::Ok)?,
                    self.result_tag(ret_ty, TagRole::Err)?,
                ],
            ),
            "closeStream" => ("rt_io_close_stream", vec![a(0)?]),
            "withStream" => ("rt_io_with_stream", vec![a(0)?, a(1)?]),
            "openTcp" | "openTcpTimeout" | "openTls" | "openTlsTimeout" | "listenTcp"
            | "listenTls" | "acceptTcp" | "acceptTcpTimeout" | "acceptTcpMany" | "localPort"
            | "closeServer" => {
                let env = self.network_env(name, args, ret_ty)?;
                (network_run_name(name), env)
            }
            other => bail!(
                "unknown @root `{}` in function `{}`",
                other,
                self.cur_name
            ),
        };
        Ok(self.make_io(env.len() as i64, &[run.to_string()], &env))
    }

    fn result_tag(&mut self, ty: TypeId, role: TagRole) -> Result<String> {
        let members = self.union_members_of(ty).unwrap_or_default();
        for m in members {
            if let Cat::Struct(def) = categorize(self.ir, m, &self.subst_any()) {
                let name = &self.ir.symbols.get(def).mangled;
                let is_ok = name.contains("Ok");
                let is_err = name.contains("Err");
                match role {
                    TagRole::Ok if is_ok => {
                        return Ok(self.struct_tags.get(&def).copied().unwrap_or(0).to_string())
                    }
                    TagRole::Err if is_err => {
                        return Ok(self.struct_tags.get(&def).copied().unwrap_or(0).to_string())
                    }
                    _ => {}
                }
            }
        }
        // Fallback: assume the standard Ok/Err layout by searching symbols.
        let want = match role {
            TagRole::Ok => ".Ok",
            TagRole::Err => ".Err",
            _ => ".Ok",
        };
        for st in &self.ir.types.structs {
            let n = &self.ir.symbols.get(st.id).mangled;
            if n.ends_with(want) || n == &want[1..] {
                return Ok(self.struct_tags.get(&st.id).copied().unwrap_or(0).to_string());
            }
        }
        bail!("cannot find {:?} constructor for type in `{}`", role, self.cur_name)
    }

    fn pair_tag(&mut self, ty: TypeId) -> Result<String> {
        if let Some(members) = self.union_members_of(ty) {
            for m in members {
                if let Cat::Struct(def) = categorize(self.ir, m, &self.subst_any()) {
                    let n = &self.ir.symbols.get(def).mangled;
                    if n.contains("Pair") {
                        return Ok(self.struct_tags.get(&def).copied().unwrap_or(0).to_string());
                    }
                }
            }
        }
        // par2 returns Result[Pair[A,B], Str]; find Pair by name.
        for st in &self.ir.types.structs {
            let n = &self.ir.symbols.get(st.id).mangled;
            if n.ends_with("Pair") || n.ends_with("StrPair") {
                return Ok(self.struct_tags.get(&st.id).copied().unwrap_or(0).to_string());
            }
        }
        bail!("cannot find Pair constructor in `{}`", self.cur_name)
    }

    fn list_tag(&mut self, ty: TypeId, role: TagRole) -> Result<String> {
        if let Some(members) = self.union_members_of(ty) {
            for m in members {
                if let Cat::Struct(def) = categorize(self.ir, m, &self.subst_any()) {
                    let n = &self.ir.symbols.get(def).mangled;
                    match role {
                        TagRole::Nil if n.contains("Nil") => {
                            return Ok(self.struct_tags.get(&def).copied().unwrap_or(0).to_string())
                        }
                        TagRole::Cons if n.contains("Cons") => {
                            return Ok(self.struct_tags.get(&def).copied().unwrap_or(0).to_string())
                        }
                        _ => {}
                    }
                }
            }
        }
        for st in &self.ir.types.structs {
            let n = &self.ir.symbols.get(st.id).mangled;
            let hit = match role {
                TagRole::Nil => n.ends_with("Nil"),
                TagRole::Cons => n.ends_with("Cons"),
                TagRole::Ok => n.contains("Ok"),
                TagRole::Err => n.contains("Err"),
            };
            if hit {
                return Ok(self.struct_tags.get(&st.id).copied().unwrap_or(0).to_string());
            }
        }
        bail!("cannot find list constructor in `{}`", self.cur_name)
    }

    fn stream_tag(&mut self, ty: TypeId) -> Result<String> {
        if let Some(members) = self.union_members_of(ty) {
            for m in members {
                if let Cat::Struct(def) = categorize(self.ir, m, &self.subst_any()) {
                    let n = &self.ir.symbols.get(def).mangled;
                    if n.contains("Stream") {
                        return Ok(self.struct_tags.get(&def).copied().unwrap_or(0).to_string());
                    }
                }
            }
        }
        for st in &self.ir.types.structs {
            if self.ir.symbols.get(st.id).mangled.contains("Stream") {
                return Ok(self.struct_tags.get(&st.id).copied().unwrap_or(0).to_string());
            }
        }
        bail!("cannot find Stream constructor in `{}`", self.cur_name)
    }

    fn chunk_tag(&mut self, ty: TypeId) -> Result<String> {
        if let Some(members) = self.union_members_of(ty) {
            for m in members {
                if let Cat::Struct(def) = categorize(self.ir, m, &self.subst_any()) {
                    let n = &self.ir.symbols.get(def).mangled;
                    if n.contains("Chunk") {
                        return Ok(self.struct_tags.get(&def).copied().unwrap_or(0).to_string());
                    }
                }
            }
        }
        for st in &self.ir.types.structs {
            if self.ir.symbols.get(st.id).mangled.contains("Chunk") {
                return Ok(self.struct_tags.get(&st.id).copied().unwrap_or(0).to_string());
            }
        }
        bail!("cannot find Chunk constructor in `{}`", self.cur_name)
    }

    fn union_members_of(&self, ty: TypeId) -> Option<Vec<TypeId>> {
        // Strip IO[...] wrappers first: the tags we need live in the payload.
        let mut t = ty;
        loop {
            match self.ir.types.get(t).clone() {
                Type::Io(inner) => t = inner,
                Type::Contract { base, .. } => t = base,
                _ => break,
            }
        }
        union_members(self.ir, t, &self.subst_any())
    }

    fn network_env(&mut self, name: &str, args: &[String], ret_ty: TypeId) -> Result<Vec<String>> {
        let ok = self.result_tag(ret_ty, TagRole::Ok)?;
        let err = self.result_tag(ret_ty, TagRole::Err)?;
        let mut env: Vec<String> = args.to_vec();
        match name {
            "openTcp" | "openTcpTimeout" | "openTls" | "openTlsTimeout" | "acceptTcp"
            | "acceptTcpTimeout" => {
                env.push(ok.clone());
                env.push(err.clone());
                env.push(self.stream_tag(ret_ty)?);
            }
            "acceptTcpMany" => {
                env.push(ok);
                env.push(err);
                env.push(self.stream_tag(ret_ty)?);
                env.push(self.list_tag(ret_ty, TagRole::Nil)?);
                env.push(self.list_tag(ret_ty, TagRole::Cons)?);
            }
            "listenTcp" | "listenTls" => {
                env.push(ok);
                env.push(err);
                env.push(self.server_tag(ret_ty)?);
            }
            "localPort" => {
                env.push(ok);
                env.push(err);
            }
            _ => {}
        }
        Ok(env)
    }

    fn server_tag(&mut self, ty: TypeId) -> Result<String> {
        if let Some(members) = self.union_members_of(ty) {
            for m in members {
                if let Cat::Struct(def) = categorize(self.ir, m, &self.subst_any()) {
                    let n = &self.ir.symbols.get(def).mangled;
                    if n.contains("Server") {
                        return Ok(self.struct_tags.get(&def).copied().unwrap_or(0).to_string());
                    }
                }
            }
        }
        for st in &self.ir.types.structs {
            if self.ir.symbols.get(st.id).mangled.contains("Server") {
                return Ok(self.struct_tags.get(&st.id).copied().unwrap_or(0).to_string());
            }
        }
        bail!("cannot find Server constructor in `{}`", self.cur_name)
    }

    // -- builtins ----------------------------------------------------------

    fn builtin_call(&mut self, name: &str, vals: &[String]) -> Result<String> {
        match name {
            "print" => {
                let v = vals
                    .first()
                    .cloned()
                    .ok_or_else(|| anyhow!("builtin print expects 1 argument"))?;
                Ok(self.make_io(1, &["rt_io_print".to_string()], &[v]))
            }
            "toStr" => {
                let v = vals
                    .first()
                    .cloned()
                    .ok_or_else(|| anyhow!("builtin toStr expects 1 argument"))?;
                Ok(self.call("", "rt_to_str", &[v]))
            }
            other => bail!("unsupported builtin `{}` in `{}`", other, self.cur_name),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum TagRole {
    Ok,
    Err,
    Nil,
    Cons,
}

fn bind_pattern_names(pattern: &Pattern, bound: &mut HashSet<String>) {
    match pattern {
        Pattern::Bind(n) => {
            bound.insert(n.clone());
        }
        Pattern::Is { bindings, .. } | Pattern::Tuple { bindings } => {
            for b in bindings {
                if b.name != "_" {
                    bound.insert(b.name.clone());
                }
            }
        }
        _ => {}
    }
}

fn trait_members(ir: &IrFile, def: DefId) -> Vec<subl_ir::TraitMember> {
    let mut out = Vec::new();
    if let Some(trait_def) = ir.types.trait_def(def) {
        for parent in &trait_def.parents {
            out.extend(trait_members(ir, *parent));
        }
        out.extend(trait_def.members.clone());
    }
    out
}

fn trait_member_index(ir: &IrFile, def: DefId, method: &str) -> Option<usize> {
    trait_members(ir, def)
        .iter()
        .position(|m| m.name == method)
}

fn network_run_name(name: &str) -> &'static str {
    match name {
        "openTcp" => "rt_io_open_tcp",
        "openTcpTimeout" => "rt_io_open_tcp_timeout",
        "openTls" => "rt_io_open_tls",
        "openTlsTimeout" => "rt_io_open_tls_timeout",
        "listenTcp" => "rt_io_listen_tcp",
        "listenTls" => "rt_io_listen_tls",
        "acceptTcp" => "rt_io_accept_tcp",
        "acceptTcpTimeout" => "rt_io_accept_tcp_timeout",
        "acceptTcpMany" => "rt_io_accept_tcp_many",
        "localPort" => "rt_io_local_port",
        "closeServer" => "rt_io_close_server",
        _ => "rt_io_bad",
    }
}

fn child_exprs(kind: &ExprKind) -> Vec<ExprId> {
    match kind {
        ExprKind::Lambda { body, .. } => vec![*body],
        ExprKind::Apply { func, args } => {
            let mut v = vec![*func];
            v.extend(args.iter().copied());
            v
        }
        ExprKind::Then { first, rest } => vec![*first, *rest],
        ExprKind::Pure { value } => vec![*value],
        ExprKind::Bind { action, rest, .. } => vec![*action, *rest],
        ExprKind::Inst { value } => vec![*value],
        ExprKind::With { receiver, body, .. } => vec![*receiver, *body],
        ExprKind::ProofIf {
            then_branch,
            else_branch,
            ..
        } => {
            let mut v = vec![*then_branch];
            if let Some(e) = else_branch {
                v.push(*e);
            }
            v
        }
        ExprKind::ProofWhen { arms, .. } => arms.iter().map(|(_, b)| *b).collect(),
        ExprKind::Call { args, .. } => args.clone(),
        ExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let mut v = vec![*cond, *then_branch];
            if let Some(e) = else_branch {
                v.push(*e);
            }
            v
        }
        ExprKind::BinOp { lhs, rhs, .. } => vec![*lhs, *rhs],
        ExprKind::Struct { args, .. } => args.clone(),
        ExprKind::Tuple(items) => items.clone(),
        ExprKind::TupleIndex { value, .. } => vec![*value],
        ExprKind::IsType { value, .. } => vec![*value],
        ExprKind::Field { receiver, .. } => vec![*receiver],
        ExprKind::MethodCall { receiver, args, .. } => {
            let mut v = vec![*receiver];
            v.extend(args.iter().copied());
            v
        }
        ExprKind::ToTrait { value, .. } => vec![*value],
        ExprKind::TraitDict { value } => vec![*value],
        ExprKind::DictCall { args, .. } => args.clone(),
        ExprKind::When { scrutinee, arms } => {
            let mut v = vec![*scrutinee];
            for arm in arms {
                if let Some(g) = arm.guard {
                    v.push(g);
                }
                v.push(arm.body);
            }
            v
        }
        ExprKind::VarDecl { value, .. } => vec![*value],
        ExprKind::Block { stmts, value } => {
            let mut v: Vec<ExprId> = stmts.clone();
            if let Some(e) = value {
                v.push(*e);
            }
            v
        }
        _ => Vec::new(),
    }
}
