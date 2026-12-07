//! Language builtins that do not appear as source symbols.
//!
//! `print` and `toStr` are injected by lowering and have no declaration in the
//! repository. The LSP still needs to complete, hover and sign them, so the
//! signatures live here in one place.

#[derive(Clone, Copy, Debug)]
pub struct Builtin {
    pub name: &'static str,
    pub detail: &'static str,
    pub params: &'static [&'static str],
    pub ret: &'static str,
    pub documentation: &'static str,
}

impl Builtin {
    pub fn returns_io(&self) -> bool {
        self.ret.starts_with("IO")
    }
}

pub const BUILTINS: &[Builtin] = &[
    Builtin {
        name: "print",
        detail: "fun print(value: Str): IO[Null]",
        params: &["value: Str"],
        ret: "IO[Null]",
        documentation:
            "Output a string to stdout. / 输出字符串到标准输出。Returns an `IO[Null]` action.",
    },
    Builtin {
        name: "toStr",
        detail: "fun toStr(value: Any): Str",
        params: &["value: Any"],
        ret: "Str",
        documentation: "Render a value as a string. / 把值转换为字符串。",
    },
];

pub fn find(name: &str) -> Option<&'static Builtin> {
    BUILTINS.iter().find(|builtin| builtin.name == name)
}

pub fn all() -> &'static [Builtin] {
    BUILTINS
}
