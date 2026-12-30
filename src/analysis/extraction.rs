//! Recognize a local contextmanager that preserves a raise-only translation.
use super::{Call, Frame, Key, Rule, changed_frames, collect::dotted_name};
use ruff_python_ast::{
    ExceptHandler, Expr, ExprContext, Stmt, StmtFunctionDef,
    comparable::{ComparableExceptHandler, ComparableExpr, ComparableStmt},
    visitor::{self, Visitor},
};
use std::collections::HashSet;

pub(super) fn function<'a>(body: &'a [Stmt], name: &str) -> Option<&'a StmtFunctionDef> {
    let mut candidates = body.iter().filter_map(|stmt| match stmt {
        Stmt::FunctionDef(f) if f.name.as_str() == name => Some(f),
        _ => None,
    });
    let first = candidates.next()?;
    candidates.next().is_none().then_some(first)
}

pub(super) fn owner<'a>(module: &'a [Stmt], class: Option<&str>) -> Option<&'a [Stmt]> {
    let Some(class) = class else {
        return Some(module);
    };
    let mut classes = module.iter().filter_map(|stmt| match stmt {
        Stmt::ClassDef(c) if c.name.as_str() == class => Some(c.body.as_slice()),
        _ => None,
    });
    let first = classes.next()?;
    classes.next().is_none().then_some(first)
}

fn decorated(module: &[Stmt], helper: &StmtFunctionDef) -> bool {
    let [decorator] = helper.decorator_list.as_slice() else {
        return false;
    };
    let Some(name) = dotted_name(&decorator.expression) else {
        return false;
    };
    module.iter().any(|stmt| match stmt {
        Stmt::Import(i) => i.names.iter().any(|alias| {
            alias.name.as_str() == "contextlib"
                && name
                    == format!(
                        "{}.contextmanager",
                        alias.asname.as_ref().unwrap_or(&alias.name)
                    )
        }),
        Stmt::ImportFrom(i)
            if i.level == 0
                && i.module
                    .as_ref()
                    .is_some_and(|m| m.as_str() == "contextlib") =>
        {
            i.names.iter().any(|alias| {
                alias.name.as_str() == "contextmanager"
                    && alias.asname.as_ref().unwrap_or(&alias.name).as_str() == name
            })
        }
        _ => false,
    })
}

// A generator's return would suppress the error, not return from the caller.
fn raises_only(body: &[Stmt]) -> bool {
    body.iter().all(|stmt| match stmt {
        Stmt::Raise(_) => true,
        Stmt::If(branch) => {
            raises_only(&branch.body)
                && branch
                    .elif_else_clauses
                    .iter()
                    .all(|clause| raises_only(&clause.body))
        }
        _ => false,
    })
}

// Moving a handler into a helper changes the scope of free names.
#[derive(Default)]
struct Names<'a> {
    bound: HashSet<&'a str>,
    read: HashSet<&'a str>,
}

impl<'a> Visitor<'a> for Names<'a> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Name(name) = expr {
            match name.ctx {
                ExprContext::Store => {
                    self.bound.insert(name.id.as_str());
                }
                ExprContext::Load => {
                    self.read.insert(name.id.as_str());
                }
                _ => {}
            }
        }
        visitor::walk_expr(self, expr);
    }
}

fn keeps_bindings(original: &StmtFunctionDef, helper: &StmtFunctionDef, method: bool) -> bool {
    let mut local = Names::default();
    local.visit_body(&original.body);
    local
        .bound
        .extend(original.parameters.iter().map(|p| p.name().as_str()));
    if method {
        local.bound.remove("self");
    } else if local.bound.contains(helper.name.as_str()) {
        return false;
    }
    let mut used = Names::default();
    used.visit_body(&helper.body);
    local.bound.is_disjoint(&used.read)
}

pub(super) fn preserves_handler(
    base: &[Stmt],
    head: &[Stmt],
    key: &Key,
    removed: &[Frame<'_>],
    previous: &Call<'_>,
    current: &Call<'_>,
) -> bool {
    let managers = |frame: &&Frame| frame.rule == Rule::SB104;
    let old: Vec<_> = previous.context.iter().filter(managers).copied().collect();
    let new: Vec<_> = current.context.iter().filter(managers).copied().collect();
    let ([], [manager]) = changed_frames(&old, &new) else {
        return false;
    };
    let Some(Expr::Call(call)) = manager.expression else {
        return false;
    };
    if manager.label != "with"
        || !call.arguments.is_empty()
        || ComparableExpr::from(previous.expr) != ComparableExpr::from(current.expr)
    {
        return false;
    }
    let (class, name) = match key.scope.rsplit_once('.') {
        Some((class, name)) => (Some(class), name),
        None => (None, key.scope.as_str()),
    };
    let (Some(original), Some(container)) = (
        owner(base, class).and_then(|body| function(body, name)),
        owner(head, class),
    ) else {
        return false;
    };
    let (scope, helper_name, method) = match call.func.as_ref() {
        Expr::Name(n) => (head, n.id.as_str(), false),
        Expr::Attribute(a)
            if class.is_some() && matches!(&*a.value,Expr::Name(n) if n.id=="self") =>
        {
            (container, a.attr.as_str(), true)
        }
        _ => return false,
    };
    let Some(helper) = function(scope, helper_name) else {
        return false;
    };
    if helper.is_async
        || helper.parameters.len() != usize::from(method)
        || (method
            && helper
                .parameters
                .args
                .first()
                .is_none_or(|p| p.name().as_str() != "self"))
        || !decorated(head, helper)
        || !keeps_bindings(original, helper, method)
    {
        return false;
    }
    let Some((Stmt::Try(block), prefix)) = helper.body.split_last() else {
        return false;
    };
    // Allow a docstring and local imports carried over from the original function.
    for stmt in prefix {
        if matches!(stmt, Stmt::Expr(s) if matches!(&*s.value,Expr::StringLiteral(_))) {
            continue;
        }
        if !matches!(stmt, Stmt::ImportFrom(_) | Stmt::Import(_))
            || !original
                .body
                .iter()
                .any(|s| ComparableStmt::from(s) == ComparableStmt::from(stmt))
        {
            return false;
        }
    }
    let Some(before) = removed.first().and_then(|f| f.protected) else {
        return false;
    };
    !before.is_star
        && !block.is_star
        && before.orelse.is_empty()
        && before.finalbody.is_empty()
        && block.orelse.is_empty()
        && block.finalbody.is_empty()
        && matches!(block.body.as_slice(), [Stmt::Expr(s)] if matches!(&*s.value,Expr::Yield(y) if y.value.is_none()))
        && removed.len() == before.handlers.len()
        && removed
            .iter()
            .all(|f| f.protected.is_some_and(|b| std::ptr::eq(b, before)))
        && block
            .handlers
            .iter()
            .all(|ExceptHandler::ExceptHandler(h)| {
                raises_only(&h.body) && matches!(h.body.last(), Some(Stmt::Raise(_)))
            })
        && before
            .handlers
            .iter()
            .map(ComparableExceptHandler::from)
            .eq(block.handlers.iter().map(ComparableExceptHandler::from))
}
