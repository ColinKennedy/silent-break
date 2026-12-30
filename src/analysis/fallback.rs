//! Identify explicit missing-value checks that replace part of a broad fallback.
use super::{
    Call, Frame, Key,
    extraction::{function, owner},
};
use ruff_python_ast::{
    CmpOp, Expr, Stmt, UnaryOp,
    comparable::{ComparableExceptHandler, ComparableExpr, ComparableStmt},
};

pub(super) fn explicit_check<'a>(
    head: &'a [Stmt],
    key: &Key,
    previous: &Call<'_>,
    current: &Call<'_>,
    removed: &[Frame<'_>],
    added: &[Frame<'_>],
) -> Option<(&'static str, &'a Expr)> {
    let ([handler], []) = (removed, added) else {
        return None;
    };
    let [fallback @ Stmt::Return(_)] = handler.body else {
        return None;
    };
    let block = handler.protected?;
    if block.handlers.len() != 1
        || block.is_star
        || !block.orelse.is_empty()
        || !block.finalbody.is_empty()
        || !matches!(handler.expression, None | Some(Expr::Name(_)))
        || matches!(handler.expression,Some(Expr::Name(n)) if n.id!="Exception" && n.id!="TypeError")
        || ComparableExpr::from(previous.expr) != ComparableExpr::from(current.expr)
    {
        return None;
    }
    let (class, name) = key
        .scope
        .rsplit_once('.')
        .map_or((None, key.scope.as_str()), |(c, n)| (Some(c), n));
    let caller = function(owner(head, class)?, name)?;
    for pair in caller.body.windows(2) {
        let same_exit = |branch: &ruff_python_ast::StmtIf| {
            branch.elif_else_clauses.is_empty()
                && matches!(branch.body.as_slice(),[exit] if ComparableStmt::from(exit)==ComparableStmt::from(fallback))
        };
        match pair {
            [Stmt::Assign(assign), Stmt::If(guard)]
                if std::ptr::eq(assign.value.as_ref(), current.expr) && same_exit(guard) =>
            {
                let [Expr::Name(row)] = assign.targets.as_slice() else {
                    continue;
                };
                let Expr::Compare(test) = guard.test.as_ref() else {
                    continue;
                };
                if test.ops.as_ref() == [CmpOp::Is]
                    && matches!(test.left.as_ref(),Expr::Name(n) if n.id==row.id)
                    && matches!(test.comparators.as_ref(), [Expr::NoneLiteral(_)])
                    && block.body.iter().any(|s| {
                        matches!(s,Stmt::Assign(a) if std::ptr::eq(a.value.as_ref(),previous.expr)
                        && matches!(a.targets.as_slice(),[Expr::Tuple(_)|Expr::List(_)]))
                    })
                {
                    return Some((
                        "The new None check keeps the old fallback for a missing result. Check whether callers also need it when the call raises or returns a malformed sequence.",
                        &guard.test,
                    ));
                }
            }
            [Stmt::If(guard), Stmt::Try(next)] if same_exit(guard) => {
                let [Stmt::If(old)] = block.body.as_slice() else {
                    continue;
                };
                if old.elif_else_clauses.is_empty()
                    && std::ptr::eq(old.test.as_ref(), previous.expr)
                    && matches!(guard.test.as_ref(),Expr::UnaryOp(u) if u.op==UnaryOp::Not && std::ptr::eq(u.operand.as_ref(),current.expr))
                    && !next.is_star
                    && block
                        .handlers
                        .iter()
                        .map(ComparableExceptHandler::from)
                        .eq(next.handlers.iter().map(ComparableExceptHandler::from))
                {
                    return Some((
                        "A false test now returns the old exception fallback. The following try keeps the handler. Check whether the test itself can raise an error that needs recovery.",
                        &guard.test,
                    ));
                }
            }
            _ => {}
        }
    }
    None
}
