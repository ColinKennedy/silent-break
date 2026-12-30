//! Compare the types of two named exception handlers without importing Python.
use super::{Frame, Mode, Rule, collect::dotted_name};
use ruff_python_ast::{
    Alias, Expr, ExprContext, Parameter, Stmt,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use std::collections::{HashMap, HashSet};

// Keep built-in ancestry separate from module names. A user-defined OSError
// must not become the parent of the built-in FileNotFoundError.
fn builtin_parents(name: &str) -> &'static [&'static str] {
    match name {
        "BaseExceptionGroup" | "GeneratorExit" | "KeyboardInterrupt" | "SystemExit"
        | "Exception" => &["BaseException"],
        "ExceptionGroup" => &["BaseExceptionGroup", "Exception"],
        "ArithmeticError" | "AssertionError" | "AttributeError" | "BufferError" | "EOFError"
        | "ImportError" | "LookupError" | "MemoryError" | "NameError" | "OSError"
        | "ReferenceError" | "RuntimeError" | "StopAsyncIteration" | "StopIteration"
        | "SyntaxError" | "SystemError" | "TypeError" | "ValueError" | "Warning" => &["Exception"],
        "FloatingPointError" | "OverflowError" | "ZeroDivisionError" => &["ArithmeticError"],
        "ModuleNotFoundError" => &["ImportError"],
        "IndexError" | "KeyError" => &["LookupError"],
        "UnboundLocalError" => &["NameError"],
        "BlockingIOError" | "ChildProcessError" | "ConnectionError" | "FileExistsError"
        | "FileNotFoundError" | "InterruptedError" | "IsADirectoryError" | "NotADirectoryError"
        | "PermissionError" | "ProcessLookupError" | "TimeoutError" => &["OSError"],
        "BrokenPipeError"
        | "ConnectionAbortedError"
        | "ConnectionRefusedError"
        | "ConnectionResetError" => &["ConnectionError"],
        "NotImplementedError" | "RecursionError" | "PythonFinalizationError" => &["RuntimeError"],
        "IndentationError" => &["SyntaxError"],
        "TabError" => &["IndentationError"],
        "UnicodeError" => &["ValueError"],
        "UnicodeDecodeError" | "UnicodeEncodeError" | "UnicodeTranslateError" => &["UnicodeError"],
        "BytesWarning"
        | "DeprecationWarning"
        | "EncodingWarning"
        | "FutureWarning"
        | "ImportWarning"
        | "PendingDeprecationWarning"
        | "ResourceWarning"
        | "RuntimeWarning"
        | "SyntaxWarning"
        | "UnicodeWarning"
        | "UserWarning" => &["Warning"],
        _ => &[],
    }
}

#[derive(Default)]
pub(super) struct Hierarchy {
    bindings: HashMap<String, String>,
    bases: HashMap<String, Vec<String>>,
    wildcard: bool,
    local: LocalBindings,
}

impl Hierarchy {
    pub(super) fn new(body: &[Stmt]) -> Self {
        let mut hierarchy = Self::default();
        for statement in body {
            match statement {
                Stmt::ClassDef(class) => {
                    let bases = class
                        .bases()
                        .iter()
                        .filter_map(dotted_name)
                        .map(|name| hierarchy.resolve(&name))
                        .collect();
                    let key = format!("local.{}", class.name);
                    hierarchy
                        .bindings
                        .insert(class.name.to_string(), key.clone());
                    hierarchy.bases.insert(key, bases);
                }
                Stmt::ImportFrom(import) => {
                    for alias in &import.names {
                        if alias.name.as_str() == "*" {
                            hierarchy.wildcard = true;
                            continue;
                        }
                        let module = import.module.as_ref().map_or("", |n| n.as_str());
                        let target = format!(
                            "{}{}.{}",
                            ".".repeat(import.level as usize),
                            module,
                            alias.name
                        );
                        let name = alias.asname.as_ref().unwrap_or(&alias.name);
                        hierarchy.bindings.insert(name.to_string(), target);
                    }
                }
                Stmt::Import(import) => {
                    for alias in &import.names {
                        let name = alias.asname.as_ref().unwrap_or(&alias.name);
                        hierarchy
                            .bindings
                            .insert(name.to_string(), alias.name.to_string());
                    }
                }
                Stmt::Assign(assign) => {
                    let target = dotted_name(&assign.value).map(|name| hierarchy.resolve(&name));
                    for expr in &assign.targets {
                        if let Expr::Name(name) = expr {
                            hierarchy.bindings.insert(
                                name.id.to_string(),
                                target
                                    .clone()
                                    .unwrap_or_else(|| format!("unknown.{}", name.id)),
                            );
                        }
                    }
                }
                _ => {}
            }
        }
        hierarchy.local.visit_body(body);
        hierarchy
    }

    pub(super) fn resolve(&self, name: &str) -> String {
        let root = name.split('.').next().unwrap_or(name);
        let path = if let Some(binding) = self.bindings.get(root) {
            format!("{binding}{}", &name[root.len()..])
        } else if !self.wildcard
            && (name == "BaseException"
                || !builtin_parents(name).is_empty()
                || matches!(name, "IOError" | "EnvironmentError"))
        {
            format!("builtins.{name}")
        } else {
            name.to_owned()
        };
        match path.as_str() {
            "builtins.IOError" | "builtins.EnvironmentError" => "builtins.OSError".to_owned(),
            _ => path,
        }
    }

    pub(super) fn descends_from(&self, child: &str, parent: &str) -> bool {
        let mut seen = HashSet::new();
        let mut pending = vec![child.to_owned()];
        while let Some(name) = pending.pop() {
            if name == parent {
                return true;
            }
            if !seen.insert(name.clone()) {
                continue;
            }
            if let Some(builtin) = name.strip_prefix("builtins.") {
                pending.extend(
                    builtin_parents(builtin)
                        .iter()
                        .map(|base| format!("builtins.{base}")),
                );
            } else if let Some(bases) = self.bases.get(&name) {
                pending.extend(bases.iter().cloned());
            }
        }
        false
    }

    pub(super) fn replacement(
        &self,
        base: &Self,
        old: &[Frame<'_>],
        new: &[Frame<'_>],
        mode: Mode,
    ) -> Option<String> {
        let ([before], [after]) = (old, new) else {
            return None;
        };
        if before.rule != Rule::SB101 || after.rule != Rule::SB101 || before.label != after.label {
            return None;
        }
        let original = dotted_name(before.expression?)?;
        let current = dotted_name(after.expression?)?;
        if original == "Exception" || current == "Exception" {
            return None;
        }
        let uncertain = || {
            (mode == Mode::Expanded).then(|| {
                format!(
                    "The handler changed from {original} to {current}. Check for a coordinated rename. If the types differ, test whether a previously handled failure still reaches this handler."
                )
            })
        };
        if base.local.shadows(&original, before) || self.local.shadows(&current, after) {
            return uncertain();
        }
        let parent = base.resolve(&original);
        let child = self.resolve(&current);
        if self.descends_from(&parent, &child) {
            return None;
        }
        if self.descends_from(&child, &parent) {
            return Some(format!(
                "The handler narrowed from {original} to {current}. Other {original} exceptions bypass this handler. Test one and check whether the caller still gets the expected result or exception."
            ));
        }
        uncertain()
    }
}

// Local bindings can invalidate the module-level resolution of an exception.
// Keep these cases for expanded review instead of guessing their runtime types.
#[derive(Default)]
struct LocalBindings {
    scope: Option<TextRange>,
    names: HashMap<String, Vec<TextRange>>,
}

impl LocalBindings {
    fn bind(&mut self, name: &str) {
        if let Some(scope) = self.scope {
            self.names.entry(name.to_owned()).or_default().push(scope);
        }
    }

    fn shadows(&self, name: &str, frame: &Frame<'_>) -> bool {
        self.names
            .get(name.split('.').next().unwrap_or(name))
            .is_some_and(|ranges| ranges.iter().any(|range| range.contains(frame.offset)))
    }
}

impl<'a> Visitor<'a> for LocalBindings {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        let outer = self.scope;
        match stmt {
            Stmt::FunctionDef(function) => {
                self.bind(function.name.as_str());
                self.scope = Some(stmt.range());
            }
            Stmt::ClassDef(class) => {
                self.bind(class.name.as_str());
                self.scope = Some(stmt.range());
            }
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
        self.scope = outer;
    }

    fn visit_alias(&mut self, alias: &'a Alias) {
        self.bind(alias.asname.as_ref().unwrap_or(&alias.name).as_str());
    }

    fn visit_parameter(&mut self, parameter: &'a Parameter) {
        self.bind(parameter.name.as_str());
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Name(name) = expr
            && name.ctx == ExprContext::Store
        {
            self.bind(name.id.as_str());
        }
        visitor::walk_expr(self, expr);
    }
}
