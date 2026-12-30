//! Detect a filter removed between a local binding and an unchanged unpacking call.
use super::{Call, Change, Finding, Frame, Key, Location, Rule, Source};
use ruff_python_ast::{
    Expr, Stmt,
    comparable::ComparableExpr,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextSize};
use std::collections::HashMap;

pub(super) struct Inputs<'a> {
    base: Bindings<'a>,
    head: Bindings<'a>,
}

impl<'a> Inputs<'a> {
    pub(super) fn new(base: &'a [Stmt], head: &'a [Stmt]) -> Self {
        let mut base_inputs = Bindings::default();
        base_inputs.visit_body(base);
        let mut head_inputs = Bindings::default();
        if base_inputs.0.values().any(|input| input.filter.is_some()) {
            head_inputs.visit_body(head);
        }
        Self {
            base: base_inputs,
            head: head_inputs,
        }
    }

    pub(super) fn removed_filter(
        &self,
        key: &Key,
        previous: &Call<'_>,
        current: &Call<'_>,
        before: &Source,
        after: &Source,
    ) -> Option<Finding> {
        let old = self.base.0.get(&previous.expr.start())?;
        let filter = old.filter?;
        let new = self.head.0.get(&current.expr.start())?;
        if new.filter.is_some()
            || ComparableExpr::from(old.origin) != ComparableExpr::from(new.origin)
            || ComparableExpr::from(previous.expr) != ComparableExpr::from(current.expr)
        {
            return None;
        }
        let from = [Frame {
            rule: Rule::SB106,
            label: "filter",
            expression: Some(filter),
            offset: filter.start(),
            line: before.text[..usize::from(filter.start())]
                .matches('\n')
                .count()
                + 1,
            protected: None,
            no_return: false,
            body: &[],
        }];
        Some(Finding {
            code: Rule::SB106,
            scope: key.scope.clone(),
            callee: key.callee.clone(),
            before: Location::new(before, previous.line, &from),
            after: Location::new(after, current.line, &[]),
            advice: format!(
                "The filter on *{} was removed. Test a previously excluded item. Should {}() receive it, or should the caller still exclude it?",
                old.name, key.callee
            ),
            pending: None,
            offset: current.expr.start(),
            change: Change::new(before, after, &from, &[]),
        })
    }
}

struct Binding<'a> {
    name: &'a str,
    origin: &'a Expr,
    filter: Option<&'a Expr>,
}

#[derive(Default)]
struct Bindings<'a>(HashMap<TextSize, Binding<'a>>);

impl<'a> Visitor<'a> for Bindings<'a> {
    fn visit_body(&mut self, body: &'a [Stmt]) {
        for (index, stmt) in body.iter().enumerate() {
            if let Some((offset, binding)) = binding(&body[..index], stmt) {
                self.0.insert(offset, binding);
            }
        }
        visitor::walk_body(self, body);
    }
}

// Accept only adjacent statements. Intervening mutations, aliases and alternate
// branches would require knowing which value actually reaches the call.
fn binding<'a>(prefix: &'a [Stmt], stmt: &'a Stmt) -> Option<(TextSize, Binding<'a>)> {
    let (test, action) = match stmt {
        Stmt::If(branch) => (Some(branch.test.as_ref()), branch.body.first()?),
        _ => (None, stmt),
    };
    let Expr::Call(call) = (match action {
        Stmt::Return(ret) => ret.value.as_deref()?,
        Stmt::Expr(expr) => &expr.value,
        Stmt::Assign(assign) => &assign.value,
        _ => return None,
    }) else {
        return None;
    };
    let [Expr::Starred(star)] = call.arguments.args.as_ref() else {
        return None;
    };
    let Expr::Name(arg) = star.value.as_ref() else {
        return None;
    };
    let name = arg.id.as_str();
    let (origin, filter) = match test {
        Some(Expr::Named(named)) if is_name(&named.target, name) => (named.value.as_ref(), None),
        None | Some(Expr::Name(_)) if test.is_none_or(|test| is_name(test, name)) => {
            let (last, earlier) = prefix.split_last()?;
            if let Some(filter) = filter(last, name) {
                (assignment(earlier.last()?, name)?, Some(filter))
            } else {
                (assignment(last, name)?, None)
            }
        }
        _ => return None,
    };
    Some((
        call.start(),
        Binding {
            name,
            origin,
            filter,
        },
    ))
}

fn is_name(expr: &Expr, name: &str) -> bool {
    matches!(expr, Expr::Name(n) if n.id == name)
}

fn assignment<'a>(stmt: &'a Stmt, name: &str) -> Option<&'a Expr> {
    let Stmt::Assign(assign) = stmt else {
        return None;
    };
    let [target] = assign.targets.as_slice() else {
        return None;
    };
    is_name(target, name).then_some(&assign.value)
}

fn filter<'a>(stmt: &'a Stmt, name: &str) -> Option<&'a Expr> {
    let assignment_stmt = if let Stmt::If(branch) = stmt {
        let (last, setup) = branch.body.split_last()?;
        if !branch.elif_else_clauses.is_empty()
            || !setup.iter().all(|stmt| {
                matches!(stmt, Stmt::Assign(a)
                if matches!(a.targets.as_slice(), [Expr::Name(n)] if n.id != name))
            })
        {
            return None;
        }
        last
    } else {
        stmt
    };
    let Expr::ListComp(list) = assignment(assignment_stmt, name)? else {
        return None;
    };
    let [generator] = list.generators.as_slice() else {
        return None;
    };
    let Expr::Name(target) = &generator.target else {
        return None;
    };
    let [condition] = generator.ifs.as_slice() else {
        return None;
    };
    (is_name(&generator.iter, name)
        && is_name(&list.elt, target.id.as_str())
        && !generator.is_async)
        .then_some(condition)
}
