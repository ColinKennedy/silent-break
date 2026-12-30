//! Resolve local helpers whose annotations rule out normal completion.
use super::collect::dotted_name;
use ruff_python_ast::{Expr, Stmt};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Helpers {
    sync: HashSet<String>,
    asynchronous: HashSet<String>,
}

impl Helpers {
    pub(super) fn new(body: &[Stmt]) -> Self {
        let mut annotations = HashSet::new();
        for stmt in body {
            match stmt {
                Stmt::Import(import) => {
                    for name in &import.names {
                        if name.name.as_str() == "typing" {
                            let module = name.asname.as_ref().unwrap_or(&name.name);
                            annotations.insert(format!("{module}.NoReturn"));
                        }
                    }
                }
                Stmt::ImportFrom(import)
                    if import.level == 0
                        && import
                            .module
                            .as_ref()
                            .is_some_and(|m| m.as_str() == "typing") =>
                {
                    for name in &import.names {
                        if name.name.as_str() == "NoReturn" {
                            annotations
                                .insert(name.asname.as_ref().unwrap_or(&name.name).to_string());
                        }
                    }
                }
                _ => {}
            }
        }
        let mut helpers = Self::default();
        if !annotations.is_empty() {
            helpers.index(body, "", &annotations);
        }
        helpers
    }

    fn index(&mut self, body: &[Stmt], prefix: &str, annotations: &HashSet<String>) {
        for stmt in body {
            match stmt {
                Stmt::ClassDef(class) => self.index(
                    &class.body,
                    &format!("{prefix}{}.", class.name),
                    annotations,
                ),
                Stmt::FunctionDef(function) => {
                    let Some(result) = function.returns.as_deref() else {
                        continue;
                    };
                    let annotated = match result {
                        Expr::StringLiteral(text) => annotations.contains(text.value.to_str()),
                        ty => dotted_name(ty).is_some_and(|name| annotations.contains(&name)),
                    };
                    if annotated {
                        let names = if function.is_async {
                            &mut self.asynchronous
                        } else {
                            &mut self.sync
                        };
                        names.insert(format!("{prefix}{}", function.name));
                    }
                }
                _ => {}
            }
        }
    }

    pub(super) fn ends(&self, body: &[Stmt], scope: &[&str]) -> bool {
        let Some(Stmt::Expr(statement)) = body.last() else {
            return false;
        };
        let (expr, names) = match statement.value.as_ref() {
            Expr::Await(wait) => (wait.value.as_ref(), &self.asynchronous),
            expr => (expr, &self.sync),
        };
        let Expr::Call(call) = expr else { return false };
        if names.is_empty() {
            return false;
        }
        let Some(name) = dotted_name(&call.func) else {
            return false;
        };
        if let Some(("self" | "cls", method)) = name.split_once('.')
            && let Some((_, owner)) = scope.split_last()
            && !owner.is_empty()
        {
            return names.contains(&format!("{}.{method}", owner.join(".")));
        }
        names.contains(&name)
    }
}
