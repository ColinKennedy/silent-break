//! Evidence that separate translations moved into a shared handler.
//! This can lower review priority. It does not establish runtime equivalence.
use super::{Frame, collect::dotted_name, hierarchy::Hierarchy};
use ruff_python_ast::{
    ExceptHandler, Expr, Stmt, StmtRaise,
    comparable::{ComparableExpr, ComparableKeyword, ComparableStmt},
};

fn same(a: &Expr, b: &Expr) -> bool {
    ComparableExpr::from(a) == ComparableExpr::from(b)
}

fn named(expr: &Expr, name: &str) -> bool {
    matches!(expr, Expr::Name(n) if n.id == name)
}

fn dispatch<'a>(stmt: &'a Stmt, binding: &str, ty: &Expr) -> Option<&'a [Stmt]> {
    let Stmt::If(branch) = stmt else { return None };
    let Expr::Call(call) = branch.test.as_ref() else {
        return None;
    };
    let [err, expected] = call.arguments.args.as_ref() else {
        return None;
    };
    (branch.elif_else_clauses.is_empty()
        && named(&call.func, "isinstance")
        && call.arguments.keywords.is_empty()
        && named(err, binding)
        && same(ty, expected))
    .then_some(&branch.body)
}

// A wrapper may now receive the same chained exception as an extra cause keyword.
// Keep all original constructor arguments, the exception type and chaining intact.
fn adds_cause(old: &StmtRaise, new: &StmtRaise, binding: &str) -> bool {
    let (Some(Expr::Call(a)), Some(Expr::Call(b))) = (old.exc.as_deref(), new.exc.as_deref())
    else {
        return false;
    };
    let Some((cause, rest)) = b.arguments.keywords.split_last() else {
        return false;
    };
    old.cause.as_deref().is_some_and(|e| named(e, binding))
        && new.cause.as_deref().is_some_and(|e| named(e, binding))
        && same(&a.func, &b.func)
        && a.arguments.args.iter().map(ComparableExpr::from).eq(b
            .arguments
            .args
            .iter()
            .map(ComparableExpr::from))
        && a.arguments
            .keywords
            .iter()
            .map(ComparableKeyword::from)
            .eq(rest.iter().map(ComparableKeyword::from))
        && cause.arg.as_ref().is_some_and(|k| k.as_str() == "cause")
        && named(&cause.value, binding)
}

fn same_inputs(a: &[Expr], b: &[Expr]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| keeps_input(x, y))
}

// A single-argument adapter around an unpacked iterable may have disappeared.
// Retain the source expression, the generator filter and every other argument.
fn keeps_input(old: &Expr, new: &Expr) -> bool {
    if same(old, new) {
        return true;
    }
    match (old, new) {
        (Expr::Starred(a), Expr::Starred(b)) => {
            let Expr::Call(wrapper) = a.value.as_ref() else {
                return false;
            };
            wrapper.arguments.keywords.is_empty()
                && matches!(wrapper.arguments.args.as_ref(), [value] if same(value, &b.value))
        }
        (Expr::Tuple(a), Expr::Tuple(b)) => same_inputs(&a.elts, &b.elts),
        (Expr::Call(a), Expr::Call(b)) => {
            same(&a.func, &b.func)
                && a.arguments.keywords.is_empty()
                && b.arguments.keywords.is_empty()
                && same_inputs(&a.arguments.args, &b.arguments.args)
        }
        (Expr::Generator(a), Expr::Generator(b)) => {
            let ([x], [y]) = (a.generators.as_slice(), b.generators.as_slice()) else {
                return false;
            };
            x.is_async == y.is_async
                && same(&a.elt, &b.elt)
                && same(&x.target, &y.target)
                && x.ifs
                    .iter()
                    .map(ComparableExpr::from)
                    .eq(y.ifs.iter().map(ComparableExpr::from))
                && keeps_input(&x.iter, &y.iter)
        }
        _ => false,
    }
}

fn same_step(a: &Stmt, b: &Stmt, binding: &str) -> bool {
    match (a, b) {
        (Stmt::Return(_), Stmt::Return(_)) => ComparableStmt::from(a) == ComparableStmt::from(b),
        (Stmt::Raise(x), Stmt::Raise(y)) => {
            x.exc.is_some()
                && (ComparableStmt::from(a) == ComparableStmt::from(b) || adds_cause(x, y, binding))
        }
        (Stmt::If(x), Stmt::If(y)) => {
            x.elif_else_clauses.is_empty()
                && y.elif_else_clauses.is_empty()
                && same(&x.test, &y.test)
                && same_paths(&x.body, &y.body, binding)
        }
        (Stmt::Assign(x), Stmt::Assign(y)) => {
            let ([Expr::Name(lhs)], [Expr::Name(rhs)]) =
                (x.targets.as_slice(), y.targets.as_slice())
            else {
                return false;
            };
            lhs.id == rhs.id && lhs.id != binding && keeps_input(&x.value, &y.value)
        }
        _ => false,
    }
}

fn same_paths(old: &[Stmt], new: &[Stmt], binding: &str) -> bool {
    old.len() == new.len() && old.iter().zip(new).all(|(a, b)| same_step(a, b, binding))
}

// A leading close operation may itself fail. Keep it in expanded review.
fn closes(stmt: &Stmt) -> bool {
    let Stmt::Expr(s) = stmt else { return false };
    let Expr::Call(call) = s.value.as_ref() else {
        return false;
    };
    call.arguments.is_empty()
        && matches!(call.func.as_ref(), Expr::Attribute(a) if a.attr.as_str() == "close")
}

// An unbound handler can gain an exception name without changing a literal fallback.
fn compatible_binding(handler: &ExceptHandler, binding: &str) -> bool {
    let ExceptHandler::ExceptHandler(handler) = handler;
    if let Some(name) = &handler.name {
        return name.as_str() == binding;
    }
    match handler.body.as_slice() {
        [Stmt::Raise(r)] => r.exc.is_none(),
        [Stmt::Return(ret)] => matches!(
            ret.value.as_deref(),
            None | Some(
                Expr::NoneLiteral(_)
                    | Expr::BooleanLiteral(_)
                    | Expr::StringLiteral(_)
                    | Expr::NumberLiteral(_)
            )
        ),
        _ => false,
    }
}

pub(super) fn translations(
    from: &[Frame<'_>],
    to: &[Frame<'_>],
    base: &[Stmt],
    head: &[Stmt],
) -> Option<String> {
    let ([specific @ .., fallback], [shared]) = (from, to) else {
        return None;
    };
    if specific.is_empty() || !fallback.same_condition(shared) {
        return None;
    }
    let before = fallback.protected?;
    let after = shared.protected?;
    if before.is_star
        || after.is_star
        || before.handlers.len() != from.len()
        || !from
            .iter()
            .all(|f| f.protected.is_some_and(|b| std::ptr::eq(b, before)))
    {
        return None;
    }
    let [ExceptHandler::ExceptHandler(handler)] = after.handlers.as_slice() else {
        return None;
    };
    let binding = handler.name.as_ref()?.as_str();
    if !compatible_binding(before.handlers.last()?, binding) {
        return None;
    }
    let parent = dotted_name(shared.expression?)?;
    let [default @ (Stmt::Raise(_) | Stmt::Return(_))] = fallback.body else {
        return None;
    };
    let (tail, mut branches) = handler.body.split_last()?;
    if ComparableStmt::from(tail) != ComparableStmt::from(default) {
        return None;
    }
    let cleanup = branches.first().is_some_and(closes);
    if cleanup {
        branches = &branches[1..];
    }
    if branches.len() != specific.len() {
        return None;
    }
    let mut children = Vec::new();
    for (i, (old, branch)) in specific.iter().zip(branches).enumerate() {
        if !compatible_binding(&before.handlers[i], binding) {
            return None;
        }
        let ty = old.expression?;
        let dispatch_body = dispatch(branch, binding, ty)?;
        let (last, prefix) = old.body.split_last()?;
        if !matches!(last, Stmt::Raise(_) | Stmt::Return(_)) {
            return None;
        }
        // Only the final branch can fall through to the shared translation.
        let shares_tail = i + 1 == specific.len()
            && ComparableStmt::from(last) == ComparableStmt::from(tail)
            && same_paths(prefix, dispatch_body, binding);
        if !shares_tail && !same_paths(old.body, dispatch_body, binding) {
            return None;
        }
        children.push(dotted_name(ty)?);
    }

    let original = Hierarchy::new(base);
    let current = Hierarchy::new(head);
    let broad = current.resolve(&parent);
    if original.resolve(&parent) != broad {
        return None;
    }
    for ty in &children {
        let child = current.resolve(ty);
        if original.resolve(ty) != child {
            return None;
        }
        // External siblings suggest a common hierarchy only when the
        // namespace and the explicit dispatch agree. Ask for review.
        let siblings = ty
            .rsplit_once('.')
            .zip(parent.rsplit_once('.'))
            .is_some_and(|((a, _), (b, _))| a == b && a != "builtins")
            && !child.starts_with("builtins.")
            && !child.starts_with("local.");
        if !siblings && !current.descends_from(&child, &broad) {
            return None;
        }
    }
    let first = if cleanup {
        " Check that close() cannot mask the original failure."
    } else {
        ""
    };
    Some(format!(
        "The {parent} handler now checks {} with isinstance. Verify that it catches each type and preserves the previous return value or exception details.{first}",
        children.join(", ")
    ))
}
