//! Distinguish unresolved setup and exception-adapter edits from proven loss of a fallback.
use super::{
    Call, Frame, Key,
    collect::dotted_name,
    extraction::{function, owner},
};
use ruff_python_ast::{
    CmpOp, Expr, Stmt, StmtTry,
    comparable::{ComparableExceptHandler, ComparableExpr, ComparableStmt},
};
use std::collections::HashSet;

pub(super) fn uncertain(
    base: &[Stmt],
    head: &[Stmt],
    key: &Key,
    (previous, current): (&Call<'_>, &Call<'_>),
    removed: &[Frame<'_>],
    added: &[Frame<'_>],
) -> Option<&'static str> {
    if removed.len() < 2
        || ComparableExpr::from(previous.expr) != ComparableExpr::from(current.expr)
    {
        return None;
    }
    let block = removed[0].protected?;
    if block.is_star
        || !removed
            .iter()
            .all(|f| f.protected.is_some_and(|b| std::ptr::eq(b, block)))
    {
        return None;
    }
    if added.is_empty() {
        if block.handlers.len() == removed.len()
            && removed
                .iter()
                .all(|frame| frame.expression.is_some_and(specific))
            && hoisted_setup(base, head, key, block, previous.expr, current.expr)?
        {
            return Some(
                "This setup call moved before the same try block. Its local helper returns through other methods. Can any of them raise a previously caught error? If so, verify that bypassing the handlers is intentional.",
            );
        }
    } else if shared_fallback(base, head, removed, added)? {
        return Some(
            "The handlers still invoke the same fallback, but some exception types changed. Check that the callee translates each old failure into a covered type. An untranslated error could now escape.",
        );
    }
    None
}

fn specific(expr: &Expr) -> bool {
    match expr {
        Expr::Tuple(types) => types.elts.iter().all(specific),
        _ => dotted_name(expr)
            .is_some_and(|n| !matches!(n.rsplit('.').next(), Some("Exception" | "BaseException"))),
    }
}

fn same_body(left: &[Stmt], right: &[Stmt]) -> bool {
    left.iter()
        .map(ComparableStmt::from)
        .eq(right.iter().map(ComparableStmt::from))
}

// The assignment alone must move out. Preserve the rest of the try, including cleanup.
fn hoisted_setup(
    base: &[Stmt],
    head: &[Stmt],
    key: &Key,
    block: &StmtTry,
    previous: &Expr,
    current: &Expr,
) -> Option<bool> {
    let (first, rest) = block.body.split_first()?;
    let Stmt::Assign(assign) = first else {
        return None;
    };
    if !std::ptr::eq(assign.value.as_ref(), previous)
        || rest.is_empty()
        || !matches!(assign.targets.as_slice(), [Expr::Name(_)])
    {
        return None;
    }
    let (class, caller) = key.scope.split_once('.')?;
    let name = key.callee.strip_prefix("self.")?;
    let class_body = owner(head, Some(class))?;
    let helper = function(class_body, name)?;
    let original = function(owner(base, Some(class))?, name)?;
    let Expr::Name(output) = helper.returns.as_deref()? else {
        return None;
    };
    if helper.is_async
        || !helper.decorator_list.is_empty()
        || !same_body(&original.body, &helper.body)
        || helper.parameters.len() != 2
        || !converts_input(
            &helper.body,
            helper.parameters.iter().nth(1)?.name().as_str(),
            output.id.as_str(),
        )
    {
        return None;
    }
    let caller = function(class_body, caller)?;
    Some(caller.body.windows(2).any(|pair| {
        let [stmt @ Stmt::Assign(moved), Stmt::Try(next)] = pair else {
            return false;
        };
        std::ptr::eq(moved.value.as_ref(), current)
            && ComparableStmt::from(stmt) == ComparableStmt::from(first)
            && !next.is_star
            && same_body(rest, &next.body)
            && same_body(&block.orelse, &next.orelse)
            && same_body(&block.finalbody, &next.finalbody)
            && block
                .handlers
                .iter()
                .map(ComparableExceptHandler::from)
                .eq(next.handlers.iter().map(ComparableExceptHandler::from))
    }))
}

// Require a factory for the annotated result and a copy path for existing values.
// A method name is only a clue. Overridden copies and factories can still raise.
fn converts_input(body: &[Stmt], input: &str, output: &str) -> bool {
    let named = |expr: &Expr, name: &str| matches!(expr, Expr::Name(n) if n.id == name);
    let mut typed = false;
    let mut copies_input = false;
    let mut factory = false;
    let mut check_return = |stmt: &Stmt| {
        let Stmt::Return(ret) = stmt else {
            return false;
        };
        let Some(Expr::Call(call)) = ret.value.as_deref() else {
            return false;
        };
        let Expr::Attribute(method) = call.func.as_ref() else {
            return false;
        };
        if named(&method.value, output)
            && call.arguments.keywords.is_empty()
            && matches!(call.arguments.args.as_ref(), [arg] if named(arg, input))
        {
            factory = true;
            return true;
        }
        copies_input |= named(&method.value, input);
        matches!(method.attr.as_str(), "copy" | "clone")
            && call.arguments.is_empty()
            && (named(&method.value, input)
                || matches!(method.value.as_ref(), Expr::Attribute(a) if named(&a.value, "self")))
    };
    let valid = body.iter().all(|stmt| match stmt {
        Stmt::Expr(s) => matches!(&*s.value, Expr::StringLiteral(_)),
        Stmt::If(branch) => {
            match branch.test.as_ref() {
                Expr::Call(c) if named(&c.func, "isinstance")
                    && matches!(c.arguments.args.as_ref(), [arg, ty] if named(arg, input) && named(ty, output)) => typed = true,
                Expr::Compare(c) if c.ops.as_ref() == [CmpOp::Is] && named(&c.left, input)
                    && matches!(c.comparators.as_ref(), [Expr::Name(_) | Expr::NoneLiteral(_)]) => (),
                _ => return false,
            }
            matches!(branch.body.as_slice(), [ret] if check_return(ret))
                && branch.elif_else_clauses.iter().all(|clause| clause.test.is_none()
                    && matches!(clause.body.as_slice(), [ret] if check_return(ret)))
        }
        _ => check_return(stmt),
    });
    valid && typed && factory && copies_input
}

fn imports(body: &[Stmt]) -> HashSet<&str> {
    body.iter()
        .filter_map(|stmt| match stmt {
            Stmt::ImportFrom(i) => Some(&i.names),
            _ => None,
        })
        .flatten()
        .map(|a| a.asname.as_ref().unwrap_or(&a.name).as_str())
        .collect()
}

fn fallback(frame: &Frame<'_>) -> Option<String> {
    let (Stmt::Expr(stmt), setup) = frame.body.split_last()? else {
        return None;
    };
    if !setup
        .iter()
        .all(|stmt| matches!(stmt, Stmt::Assign(_) | Stmt::AugAssign(_)))
    {
        return None;
    }
    let Expr::Call(call) = stmt.value.as_ref() else {
        return None;
    };
    dotted_name(&call.func)
}

// Merging identical handlers into a tuple does not by itself narrow coverage.
// Other imported exceptions switching families still warrants expanded review.
fn shared_fallback(
    base: &[Stmt],
    head: &[Stmt],
    old: &[Frame<'_>],
    new: &[Frame<'_>],
) -> Option<bool> {
    let common = fallback(&old[0])?;
    let block = new.first()?.protected?;
    if block.is_star
        || !new
            .iter()
            .all(|f| f.protected.is_some_and(|b| std::ptr::eq(b, block)))
        || !old
            .iter()
            .chain(new)
            .all(|f| fallback(f).as_ref() == Some(&common))
    {
        return None;
    }
    let old_imports = imports(base);
    let new_imports = imports(head);
    let old_names = old
        .iter()
        .map(|f| dotted_name(f.expression?))
        .collect::<Option<Vec<_>>>()?;
    let mut merged = false;
    let mut replaced = false;
    let mut retained = HashSet::new();
    for frame in new {
        let types = match frame.expression? {
            Expr::Tuple(t) => t.elts.as_slice(),
            expr => std::slice::from_ref(expr),
        };
        let mut combined = types.len() > 1;
        for ty in types {
            let name = dotted_name(ty)?;
            if let Some(index) = old_names.iter().position(|n| *n == name) {
                retained.insert(name);
                combined &= same_body(old[index].body, frame.body);
            } else {
                if !new_imports.contains(name.as_str()) || old_imports.contains(name.as_str()) {
                    return None;
                }
                combined = false;
                replaced = true;
            }
        }
        merged |= combined;
    }
    let mut dropped = old_names.iter().filter(|n| !retained.contains(*n));
    Some(
        merged
            && replaced
            && retained.len() < old_names.len()
            && dropped.all(|name| {
                let root = name.split('.').next().unwrap();
                old_imports.contains(root) && !new_imports.contains(root)
            }),
    )
}
