//! Find explicit catches that can distinguish two exception types.
use super::{
    Call, Calls, Frame, Key, Report, Rule,
    collect::{calls, dotted_name},
};
use crate::Source;
use ruff_python_ast::{CmpOp, Expr, Stmt, comparable::ComparableExpr};

pub(super) struct Translation {
    before: String,
    after: String,
    validation: bool,
}

fn receiver(guard: &Frame<'_>) -> Option<String> {
    match guard.expression? {
        Expr::Compare(test) if guard.label == "unless" && test.ops.as_ref() == [CmpOp::Is] => {
            let right = test.comparators.first()?;
            match (test.left.as_ref(), right) {
                (Expr::NoneLiteral(_), value) | (value, Expr::NoneLiteral(_)) => dotted_name(value),
                _ => None,
            }
        }
        value if guard.label == "if" => dotted_name(value),
        _ => None,
    }
}

fn catches(expr: &Expr, name: &str) -> bool {
    match expr {
        Expr::Tuple(types) => types.elts.iter().any(|ty| catches(ty, name)),
        _ => dotted_name(expr)
            .is_some_and(|ty| ty.split('.').next_back() == name.split('.').next_back()),
    }
}

fn exception_name(raised: &Expr) -> Option<String> {
    match raised {
        Expr::Call(constructor) => dotted_name(&constructor.func),
        other => dotted_name(other).filter(|name| {
            name.rsplit('.')
                .next()
                .and_then(|s| s.chars().next())
                .is_some_and(char::is_uppercase)
        }),
    }
}

impl Translation {
    pub(super) fn detect(
        old: &[Frame<'_>],
        new: &[Frame<'_>],
        previous: &Call<'_>,
        current: &Call<'_>,
    ) -> Option<Self> {
        let (guard, added) = match (old, new) {
            ([], [frame]) => (frame, true),
            ([frame], []) if frame.rule == Rule::SB101 => (frame, false),
            _ => return None,
        };
        if ComparableExpr::from(previous.expr) != ComparableExpr::from(current.expr) {
            return None;
        }
        let [Stmt::Raise(raise)] = guard.body else {
            return None;
        };
        let raised = raise.exc.as_deref()?;
        let exception = exception_name(raised)?;
        let original = match guard.rule {
            Rule::SB101 => match guard.expression? {
                Expr::Tuple(tuple) => {
                    let mut types = tuple
                        .elts
                        .iter()
                        .map(dotted_name)
                        .collect::<Option<Vec<_>>>()?;
                    types.retain(|name| *name != exception);
                    if types.len() != 1 {
                        return None;
                    }
                    types.pop()?
                }
                ty => dotted_name(ty)?,
            },
            Rule::SB102 => {
                let Expr::Call(call) = current.expr else {
                    return None;
                };
                let Expr::Attribute(method) = call.func.as_ref() else {
                    return None;
                };
                if receiver(guard)? != dotted_name(&method.value)? {
                    return None;
                }
                "AttributeError".to_string()
            }
            _ => return None,
        };
        let (before, after) = if added {
            (original, exception)
        } else {
            (exception, original)
        };
        Some(Self {
            before,
            after,
            validation: guard.rule == Rule::SB102,
        })
    }

    pub(super) fn changes_type(&self) -> bool {
        self.before.rsplit('.').next() != self.after.rsplit('.').next()
    }

    pub(super) fn removal_advice(&self) -> String {
        format!(
            "This call left the handler that converted {} to {}. The original {} may now escape. Restore the conversion if callers expect {}, or test and document propagation.",
            self.after, self.before, self.after, self.before
        )
    }

    fn handler(&self, site: &Call<'_>, path: &str) -> Option<String> {
        for frame in site.context.iter().filter(|f| f.rule == Rule::SB101) {
            let ty = frame.expression?;
            if catches(ty, "Exception") || catches(ty, "BaseException") {
                return None;
            }
            let old = catches(ty, &self.before);
            let new = catches(ty, &self.after);
            if old != new {
                let caught = if old { &self.before } else { &self.after };
                return Some(format!(
                    "This call may now expose {} instead of {}. Check the {caught} handler at {}:{} (call line {}).",
                    self.after,
                    self.before,
                    path.escape_debug(),
                    frame.line,
                    site.line
                ));
            }
            if old && new {
                return None;
            }
        }
        None
    }

    fn caller(&self, name: &str, sites: &Calls<'_>, path: &str) -> Option<String> {
        sites
            .iter()
            .filter(|(key, _)| key.callee == name)
            .flat_map(|(_, group)| group)
            .find_map(|site| self.handler(site, path))
    }

    pub(super) fn local_evidence(
        &self,
        key: &Key,
        current: &Call<'_>,
        sites: &Calls<'_>,
        path: &str,
    ) -> Option<String> {
        if self.validation
            && let Some(message) = self.handler(current, path)
        {
            return Some(message);
        }
        if let Some((owner, method)) = key.scope.rsplit_once('.') {
            return sites
                .iter()
                .filter(|(caller, _)| {
                    caller
                        .scope
                        .rsplit_once('.')
                        .is_some_and(|(parent, _)| parent == owner)
                        && (caller.callee == format!("self.{method}")
                            || caller.callee == format!("cls.{method}"))
                })
                .flat_map(|(_, group)| group)
                .find_map(|site| self.handler(site, path));
        }
        self.caller(&key.scope, sites, path)
    }
}

impl Report {
    pub fn pending_functions(&self) -> Vec<String> {
        let mut names: Vec<_> = self
            .findings
            .iter()
            .filter(|f| f.pending.is_some() && !f.scope.contains('.') && f.scope != "<module>")
            .map(|f| f.scope.clone())
            .collect();
        names.sort();
        names.dedup();
        names
    }

    pub fn check_callers(&mut self, source: Source) {
        let Ok(module) = ruff_python_parser::parse_module(&source.text) else {
            return;
        };
        let mut sites = None;
        for finding in &mut self.findings {
            let Some(guard) = &finding.pending else {
                continue;
            };
            if finding.after.path == source.path || finding.scope.contains('.') {
                continue;
            }
            let Some(path) = finding
                .after
                .path
                .strip_suffix(".py")
                .or_else(|| finding.after.path.strip_suffix(".pyw"))
            else {
                continue;
            };
            let module_path = path
                .strip_suffix("/__init__")
                .unwrap_or(path)
                .replace('/', ".");
            for statement in module.suite() {
                let name = match statement {
                    Stmt::ImportFrom(import) => {
                        let Some(origin) = &import.module else {
                            continue;
                        };
                        if module_path != origin.as_str()
                            && !module_path.ends_with(&format!(".{origin}"))
                        {
                            continue;
                        }
                        let Some(alias) = import
                            .names
                            .iter()
                            .find(|alias| alias.name.as_str() == finding.scope)
                        else {
                            continue;
                        };
                        alias.asname.as_ref().unwrap_or(&alias.name).to_string()
                    }
                    Stmt::Import(import) => {
                        let Some(alias) = import.names.iter().find(|alias| {
                            module_path == alias.name.as_str()
                                || module_path.ends_with(&format!(".{}", alias.name))
                        }) else {
                            continue;
                        };
                        format!(
                            "{}.{}",
                            alias.asname.as_ref().unwrap_or(&alias.name),
                            finding.scope
                        )
                    }
                    _ => continue,
                };
                let calls = sites
                    .get_or_insert_with(|| calls(module.suite(), &source.text, module.tokens()));
                if let Some(message) = guard.caller(&name, calls, &source.path) {
                    finding.advice = message;
                    finding.pending = None;
                    break;
                }
            }
        }
    }

    pub fn finish_review(&mut self) {
        self.findings.retain(|finding| finding.pending.is_none());
    }
}

fn types(frames: &[Frame<'_>]) -> Option<Vec<String>> {
    let mut names = Vec::new();
    for frame in frames {
        match frame.expression? {
            Expr::Tuple(tuple) => {
                for item in &tuple.elts {
                    names.push(dotted_name(item)?);
                }
            }
            ty => names.push(dotted_name(ty)?),
        }
    }
    Some(names)
}

fn conditional_raise(handler: &Frame<'_>, source: &str) -> Option<String> {
    let [Stmt::If(branch)] = handler.body else {
        return None;
    };
    if !branch.elif_else_clauses.is_empty() {
        return None;
    }
    let [Stmt::Raise(raise)] = branch.body.as_slice() else {
        return None;
    };
    let action = match raise.exc.as_deref() {
        Some(Expr::Call(call)) => format!("raised {}", dotted_name(&call.func)?),
        Some(name) => format!("raised {}", dotted_name(name)?),
        None => "re-raised the error".to_string(),
    };
    let condition = Frame::expression_preview(&branch.test, source);
    Some(format!(
        "It {action} when `{condition}` was true and otherwise let execution continue."
    ))
}

fn handler_name(handler: &Frame<'_>) -> Option<String> {
    if handler.expression.is_none() {
        return Some("bare except".to_string());
    }
    Some(types(std::slice::from_ref(handler))?.join(", "))
}

fn return_value(ret: &ruff_python_ast::StmtReturn, source: &str) -> String {
    ret.value.as_deref().map_or_else(
        || "None".to_string(),
        |value| Frame::expression_preview(value, source),
    )
}

// Describe the old handler's final action only when it has no branching prefix.
fn recovery(handler: &Frame<'_>, source: &str) -> Option<String> {
    let (last, prefix) = handler.body.split_last()?;
    if !prefix.iter().all(|stmt| {
        matches!(
            stmt,
            Stmt::Assign(_) | Stmt::Expr(_) | Stmt::AnnAssign(_) | Stmt::AugAssign(_)
        )
    }) {
        return None;
    }
    match last {
        Stmt::Return(ret) => Some(format!("returned `{}`", return_value(ret, source))),
        Stmt::Continue(_) => Some("continued the loop".to_string()),
        Stmt::Break(_) => Some("exited the loop".to_string()),
        Stmt::Expr(stmt) if matches!(stmt.value.as_ref(), Expr::Call(_)) => Some(format!(
            "called `{}`",
            Frame::expression_preview(&stmt.value, source)
        )),
        Stmt::Assign(stmt) if stmt.targets.len() == 1 => Some(format!(
            "assigned `{}` to `{}`",
            Frame::expression_preview(&stmt.value, source),
            Frame::expression_preview(&stmt.targets[0], source)
        )),
        _ => None,
    }
}

fn lost_handler(old: &[Frame<'_>], source: &str) -> Option<String> {
    if let [handler] = old {
        let name = handler_name(handler)?;
        if let Some(effect) = conditional_raise(handler, source) {
            return Some(format!(
                "This call left the {name} handler. {effect} Test the previously handled path. If propagation is intended, acknowledge the call with # silent-break: ignore[SB101]. Otherwise preserve the recovery behavior."
            ));
        }
        if let Some(action) = recovery(handler, source) {
            return Some(format!(
                "This call left the {name} handler, which {action}. A failure may now propagate. Test whether callers still need that fallback."
            ));
        }
        if let [Stmt::Raise(raise)] = handler.body {
            let effect = match raise.exc.as_deref() {
                Some(expr) => format!("raised {}", exception_name(expr)?),
                None => "re-raised the error".to_string(),
            };
            return Some(format!(
                "This call left the {name} handler, which {effect}. Test which exception reaches the caller and whether its type should change."
            ));
        }
    }
    let original = types(old)?.join(", ");
    Some(format!(
        "This call is no longer covered here by {original}. Test a matching failure. Should it propagate or should the caller still see the previous recovery behavior?"
    ))
}

fn added_raise(new: &[Frame<'_>]) -> Option<String> {
    let mut effects = Vec::new();
    for handler in new {
        let Some(Stmt::Raise(raise)) = handler.body.last() else {
            continue;
        };
        let Some(name) = handler_name(handler) else {
            continue;
        };
        let effect = match raise.exc.as_deref() {
            None => "ends in a re-raise".to_string(),
            Some(expr) => match exception_name(expr) {
                Some(ty) => format!("can raise {ty}"),
                None => "raises an explicit exception".to_string(),
            },
        };
        effects.push(format!("The {name} handler {effect}."));
    }
    if effects.is_empty() {
        return None;
    }
    Some(format!(
        "{} Test a matching failure from this call. Should the caller receive the same exception type and details?",
        effects.join(" ")
    ))
}

pub(super) fn handler_advice(
    old: &[Frame<'_>],
    new: &[Frame<'_>],
    source: &str,
    updated: &str,
) -> Option<String> {
    if old.is_empty() {
        if let [handler] = new
            && let [Stmt::Return(ret)] = handler.body
        {
            let name = handler_name(handler)?;
            let result = return_value(ret, updated);
            return Some(format!(
                "The {name} handler now covers this call and returns `{result}`. Should this failure produce that fallback or reach the caller?"
            ));
        }
        if let [handler] = new
            && let Some(action) = recovery(handler, updated)
        {
            let name = handler_name(handler)?;
            return Some(format!(
                "The {name} handler now covers this call. Its existing fallback {action}. Should failures here trigger the same recovery?"
            ));
        }
        return added_raise(new);
    }
    if new.is_empty() {
        return lost_handler(old, source);
    }
    if let ([prior], [current]) = (old, new)
        && prior.expression.is_none()
        && matches!(current.expression, Some(Expr::Name(n)) if n.id=="Exception")
    {
        let effect = recovery(prior, source)
            .map(|a| format!(" The old handler {a}."))
            .unwrap_or_default();
        return Some(format!(
            "The handler changed from bare except to except Exception. KeyboardInterrupt and SystemExit now bypass it, as does asyncio.CancelledError.{effect} Confirm these should propagate."
        ));
    }
    let before = types(old)?;
    let original = before.join(", ");
    if new.iter().chain(old).any(|frame| frame.no_return) {
        return Some(format!(
            "The catch changed from {original} to {}. A NoReturn helper stops execution, but may raise a different exception. Test which type reaches the caller.",
            types(new)?.join(", ")
        ));
    }
    let Some(after) = types(new) else {
        return Some(format!(
            "The handler for {original} changed. Expand the new exception list and test a type covered by only one version."
        ));
    };
    let current = after.join(", ");
    if original == "Exception"
        && !after
            .iter()
            .any(|n| n == "Exception" || n == "BaseException")
    {
        let clause = if after.len() > 1 {
            format!("({current})")
        } else {
            current
        };
        let previous = match old {
            [handler] => {
                recovery(handler, source).map(|action| format!(" It previously {action}."))
            }
            _ => None,
        }
        .unwrap_or_default();
        return Some(format!(
            "This handler caught Exception and now catches only {clause}.{previous} Other exceptions can escape this handler. Check which failures need recovery and add only those types. If intended, acknowledge propagation on the call line with # silent-break: ignore[SB101]."
        ));
    }
    if current == "Exception"
        && !before
            .iter()
            .any(|n| n == "Exception" || n == "BaseException")
    {
        return Some(format!(
            "The catch changed from {original} to Exception. Test an unexpected error. Should the handler recover, translate it or let it propagate?"
        ));
    }
    let extra: Vec<_> = after
        .iter()
        .filter(|ty| !before.contains(ty))
        .cloned()
        .collect();
    if !extra.is_empty() && before.iter().all(|ty| after.contains(ty)) {
        return Some(format!(
            "The handler for {original} now also catches {}. Test the fallback for the added types. Remove them if those errors should still propagate.",
            extra.join(", ")
        ));
    }
    Some(format!(
        "The catch changed from {original} to {current}. Check for a rename, then test whether callers still receive the expected result or exception."
    ))
}
