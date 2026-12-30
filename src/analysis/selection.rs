//! Select evidence for the strict and expanded review modes.
use super::{Call, Calls, Frame, Key, Mode, Rule, collect::dotted_name, extended_guard};
use ruff_python_ast::{
    BoolOp, Expr, Stmt, UnaryOp,
    comparable::{ComparableExpr, ComparableStmt},
};

pub(super) fn select(
    mode: Mode,
    code: Rule,
    key: &Key,
    removed: &[Frame<'_>],
    added: &[Frame<'_>],
    (base, calls): (&Calls<'_>, &Calls<'_>),
    (previous, current): (&Call<'_>, &Call<'_>),
) -> Option<&'static str> {
    if removed.is_empty() && added.is_empty() {
        return None;
    }
    match code {
        Rule::SB101 if removed.is_empty() => {
            // Distinguish moving a call into an existing fallback from adding recovery.
            for handler in added {
                if handler
                    .body
                    .iter()
                    .any(|stmt| matches!(stmt, Stmt::Raise(r) if r.exc.is_some()))
                {
                    return Some(code.advice(removed, added));
                }
                if handler.body.iter().any(|stmt| {
                    matches!(
                        stmt,
                        Stmt::Return(_) | Stmt::Continue(_) | Stmt::Break(_) | Stmt::Assign(_)
                    )
                }) && existing_handler(key, handler, base, calls)
                {
                    return Some(
                        "An existing fallback now covers this call too. Check whether failures in the two operations should produce the same result.",
                    );
                }
            }
            None
        }
        Rule::SB101 if mode == Mode::Strict && routine_narrowing(key, current, removed, added) => {
            None
        }
        Rule::SB101 if handler_change(removed, added, mode) => Some(code.advice(removed, added)),
        Rule::SB102
            if mode == Mode::Expanded
                && ComparableExpr::from(previous.expr) == ComparableExpr::from(current.expr)
                && removed_requirement(removed, added, current) =>
        {
            Some(
                "This call lost one of two requirements. Can evaluating the remaining condition now fail? If it succeeds without the removed check, verify the newly reachable call is safe.",
            )
        }
        Rule::SB102 => guard_change(mode, key, removed, added, calls, current),
        _ => None,
    }
}

// The collector strips a leading `not` and reverses the frame's polarity.
fn term(mut expr: &Expr, mut positive: bool) -> (&Expr, bool) {
    while let Expr::UnaryOp(unary) = expr
        && unary.op == UnaryOp::Not
    {
        expr = &unary.operand;
        positive = !positive;
    }
    (expr, positive)
}

fn requires(expr: &Expr, positive: bool, required: &Expr) -> bool {
    let (expr, positive) = term(expr, positive);
    let (test, expected) = term(required, true);
    if positive == expected && ComparableExpr::from(expr) == ComparableExpr::from(test) {
        return true;
    }
    // Every operand is necessary in a true conjunction or a false disjunction.
    matches!(expr, Expr::BoolOp(op)
        if (op.op == BoolOp::And) == positive
            && op.values.iter().any(|value| requires(value, positive, required)))
}

fn removed_requirement(old: &[Frame<'_>], new: &[Frame<'_>], current: &Call<'_>) -> bool {
    let ([before], [after]) = (old, new) else {
        return false;
    };
    let (Some(Expr::BoolOp(op)), Some(retained)) = (before.expression, after.expression) else {
        return false;
    };
    let [left, right] = op.values.as_slice() else {
        return false;
    };
    if before.label != "if" || op.op != BoolOp::And {
        return false;
    }
    [(left, right), (right, left)].iter().any(|&(kept, lost)| {
        let (test, positive) = term(kept, true);
        positive == (after.label == "if")
            && ComparableExpr::from(test) == ComparableExpr::from(retained)
            && !current.context.iter().any(|frame| {
                frame.rule == Rule::SB102
                    && frame
                        .expression
                        .is_some_and(|expr| requires(expr, frame.label == "if", lost))
            })
    })
}

fn existing_handler(key: &Key, handler: &Frame<'_>, base: &Calls<'_>, head: &Calls<'_>) -> bool {
    head.keys()
        .filter(|other| other.scope == key.scope)
        .any(|other| {
            super::pairs(other, base, head)
                .iter()
                .any(|(before, after)| {
                    after
                        .context
                        .iter()
                        .any(|f| f.rule == Rule::SB101 && f.offset == handler.offset)
                        && before.context.iter().any(|f| {
                            f.rule == Rule::SB101
                                && f.same_condition(handler)
                                && f.body
                                    .iter()
                                    .map(ComparableStmt::from)
                                    .eq(handler.body.iter().map(ComparableStmt::from))
                        })
                })
        })
}

// A bare catch narrowed to Exception still handles ordinary failures.
// Keep the specific calls where control can pass to user code or be interrupted.
fn routine_narrowing(key: &Key, current: &Call<'_>, old: &[Frame<'_>], new: &[Frame<'_>]) -> bool {
    let ([before], [after]) = (old, new) else {
        return false;
    };
    if before.expression.is_some()
        || !matches!(after.expression,Some(Expr::Name(name)) if name.id=="Exception")
        || !before
            .body
            .iter()
            .map(ComparableStmt::from)
            .eq(after.body.iter().map(ComparableStmt::from))
        || current.awaited
        || matches!(
            key.callee.rsplit('.').next(),
            Some("eval" | "exec" | "input" | "exit" | "run_cell")
        )
    {
        return false;
    }
    let target = key.callee.strip_suffix(".run").unwrap_or(&key.callee);
    current
        .parameters
        .is_none_or(|params| params.find(target).is_none())
}

fn terminal_handler(frame: &Frame<'_>) -> bool {
    frame.no_return || matches!(frame.body.last(), Some(Stmt::Raise(r)) if r.exc.is_none())
}

fn handler_change(old: &[Frame<'_>], new: &[Frame<'_>], mode: Mode) -> bool {
    let expanded = mode == Mode::Expanded;
    if new.is_empty() {
        return old
            .iter()
            .flat_map(|frame| frame.body)
            .any(|stmt| match stmt {
                Stmt::If(_) | Stmt::Return(_) => true,
                Stmt::Raise(raise) => expanded && raise.exc.is_some(),
                _ => false,
            });
    }
    // A wider handler that still terminates cannot turn failure into a fallback.
    // A NoReturn annotation alone cannot establish exception identity.
    if let [after] = new
        && matches!(after.expression,Some(Expr::Name(name)) if name.id == "Exception")
        && old.iter().all(terminal_handler)
        && terminal_handler(after)
    {
        return expanded && (after.no_return || old.iter().any(|frame| frame.no_return));
    }
    // Extending the same catch preserves coverage of the original type.
    if let ([before], [after]) = (old, new)
        && let (Some(original), Some(Expr::Tuple(types))) = (before.expression, after.expression)
        && types
            .elts
            .iter()
            .any(|ty| ComparableExpr::from(ty) == ComparableExpr::from(original))
    {
        return false;
    }
    let has_tuple = |frames: &[Frame<'_>]| {
        frames
            .iter()
            .any(|frame| matches!(frame.expression, Some(Expr::Tuple(_))))
    };
    old.iter()
        .chain(new)
        .any(|frame| matches!(frame.expression,Some(Expr::Name(name)) if name.id=="Exception"))
        || (!has_tuple(old) && has_tuple(new))
}

// Match a single interior insertion without relying on names or source text.
fn inserted_requirement(short: &Expr, long: &Expr) -> bool {
    let (Expr::BoolOp(a), Expr::BoolOp(b)) = (short, long) else {
        return false;
    };
    if a.op != BoolOp::And || b.op != BoolOp::And || a.values.len() + 1 != b.values.len() {
        return false;
    }
    let same = |(x, y): (&Expr, &Expr)| ComparableExpr::from(x) == ComparableExpr::from(y);
    let prefix = a
        .values
        .iter()
        .zip(&b.values)
        .take_while(|pair| same(*pair))
        .count();
    prefix > 0
        && prefix < a.values.len()
        && a.values[prefix..]
            .iter()
            .zip(&b.values[prefix + 1..])
            .all(same)
}

fn guard_change(
    mode: Mode,
    key: &Key,
    old: &[Frame<'_>],
    new: &[Frame<'_>],
    calls: &Calls<'_>,
    current: &Call<'_>,
) -> Option<&'static str> {
    if mode == Mode::Expanded && old.is_empty()
        && let Some(target) = current.retry
        && let Some(loop_frame) = current.context.iter().rev().find(|f| f.rule == Rule::SB103)
        && new.iter().any(|frame| frame.offset > loop_frame.offset
            && matches!(frame.body.last(), Some(Stmt::Return(ret)) if matches!(ret.value.as_deref(),Some(Expr::Name(n)) if n.id.as_str()==target))) {
        return Some("A new early return skips the retry and the check after the loop. Test a failed first attempt that would succeed on retry. Should the caller receive the first result instead?");
    }
    // A formerly terminal return became an assignment before the fallback.
    if let ([guard], []) = (old, new)
        && let Some(Stmt::Return(ret)) = guard.body.last()
        && let Some(value @ Expr::Call(call)) = ret.value.as_deref()
        && matches!(call.func.as_ref(), Expr::Attribute(_))
        && let Some(callee) = dotted_name(&call.func)
        && let Some(sites) = calls.get(&Key {
            scope: key.scope.clone(),
            callee,
        })
        && sites.iter().any(|site| {
            site.assigned
                && site.line < current.line
                && ComparableExpr::from(value) == ComparableExpr::from(site.expr)
        })
    {
        return Some(
            "An earlier return became an assignment. Check whether the fallback now runs after a successful call.",
        );
    }
    if mode == Mode::Expanded
        && old.is_empty()
        && let [guard] = new
        && let Some(Expr::Name(name)) = guard.expression
        && current.assigned
        && current.parameters.is_some_and(|params| {
            params
                .kwonlyargs
                .iter()
                .any(|param| param.name().as_str() == name.id.as_str())
        })
    {
        return Some(
            "Toggle the parameter and check which value is available when the assignment is skipped.",
        );
    }
    for before in old {
        for after in new {
            let (Some(a), Some(b)) = (before.expression, after.expression) else {
                continue;
            };
            if before.label != after.label {
                continue;
            }
            if mode == Mode::Expanded && (inserted_requirement(a, b) || inserted_requirement(b, a))
            {
                return Some(
                    "An interior check changed. Check whether the other conditions already imply it. If execution can differ, compare the result and side effects.",
                );
            }
            if (mode == Mode::Expanded
                || (old.len() == 1 && new.len() == 1 && before.label == "if"))
                && extended_guard(before, after) == Some(BoolOp::And)
                && let Expr::Compare(test) = a
                && dotted_name(&test.left).as_deref() == Some(&key.callee)
            {
                return Some(
                    "Supply the callback and make the additional condition false. Check whether the caller still expects notification.",
                );
            }
            if mode == Mode::Expanded
                && old.len() == 1
                && new.len() == 1
                && extended_guard(before, after).is_some()
                && !checks_item_validity(b, current.expr)
                && (matches!(key.callee.rsplit('.').next(), Some("append" | "pop"))
                    || current.delegated)
            {
                return Some(
                    "Make the added condition decisive. Compare the items produced or removed on this path.",
                );
            }
        }
    }
    None
}

// A validity check on the exact item being appended commonly excludes dead wrappers.
fn checks_item_validity(test: &Expr, operation: &Expr) -> bool {
    let (Expr::BoolOp(condition), Expr::Call(call)) = (test, operation) else {
        return false;
    };
    let [_, Expr::Call(check)] = condition.values.as_slice() else {
        return false;
    };
    condition.op == BoolOp::And
        && matches!(call.func.as_ref(), Expr::Attribute(a) if a.attr.as_str() == "append")
        && matches!(
            dotted_name(&check.func).as_deref(),
            Some("is_alive" | "is_valid")
        )
        && check.arguments.keywords.is_empty()
        && matches!((&*check.arguments.args, &*call.arguments.args), ([arg], [item]) if ComparableExpr::from(arg)==ComparableExpr::from(item))
}
