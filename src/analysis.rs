//! Compare the conditions around unambiguous calls in the same lexical scope.
mod arguments;
mod collect;
mod defensive;
mod extraction;
mod fallback;
mod hierarchy;
mod local_calls;
mod recovery;
mod selection;
mod terminal;

use crate::Source;
use ruff_python_ast::{BoolOp, Expr, comparable::ComparableExpr};
use ruff_text_size::{Ranged, TextSize};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap},
    fmt,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub enum Rule {
    SB101,
    SB102,
    SB103,
    SB104,
    SB105,
    SB106,
}

impl Rule {
    fn label(self) -> &'static str {
        match self {
            Self::SB101 => "exception handlers",
            Self::SB102 => "branch conditions",
            Self::SB103 => "enclosing loops",
            Self::SB104 => "active context managers",
            Self::SB105 => "enclosing finally blocks",
            Self::SB106 => "filters on unpacked arguments",
        }
    }

    fn advice(self, from: &[Frame], to: &[Frame]) -> &'static str {
        match self {
            Self::SB106 => "Check whether the callee accepts previously filtered arguments.",
            Self::SB101 if from.is_empty() => {
                "Test a matching failure. Does the handler return, translate or re-raise it? Check the result and exception the caller receives."
            }
            Self::SB101 if to.is_empty() => {
                "Make this call raise a previously handled error. Verify whether the caller still needs the fallback before restoring the handler."
            }
            Self::SB102 if from.iter().zip(to).any(|(a, b)| a.changed_operator(b)) => {
                "Test an input that distinguishes the two comparisons, including equality for an inclusive boundary. Verify whether the call should run."
            }
            Self::SB102 if from.is_empty() => {
                "Exercise the path that now skips this call. Check whether its result or side effects are still required there."
            }
            Self::SB101 => {
                "If this call raises a matching error, should the handler run? Check for renamed exceptions and test the failure path before changing the boundary."
            }
            Self::SB102 => {
                "Check whether another step now enforces the guard. Test both paths before deciding to restore the original condition."
            }
            Self::SB103 => {
                "Check how often this call should run. Verify its count and order with zero and two iterations."
            }
            Self::SB105 if from.is_empty() => {
                "Is this call always safe if the try block fails? close() usually is. commit() may save partial work."
            }
            Self::SB105 => {
                "Does this call now run earlier, or can it be skipped safely on failure? Skipping close() may leak resources. Skipping commit() may be intentional."
            }
            Self::SB104 => {
                "Check whether the context should be active during this call. Test resource state and cleanup when the call fails."
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Frame<'a> {
    protected: Option<&'a ruff_python_ast::StmtTry>,
    no_return: bool,
    body: &'a [ruff_python_ast::Stmt],
    rule: Rule,
    label: &'static str,
    expression: Option<&'a Expr>,
    offset: TextSize,
    line: usize,
}

// Ignore renamed variables. An operator change on the same operands gives
// the editor a specific way to distinguish the two paths.
impl Frame<'_> {
    fn changed_operator(&self, other: &Self) -> bool {
        let (Some(Expr::Compare(left)), Some(Expr::Compare(right))) =
            (self.expression, other.expression)
        else {
            return false;
        };
        left.ops != right.ops
            && ComparableExpr::from(left.left.as_ref()) == ComparableExpr::from(right.left.as_ref())
            && left
                .comparators
                .iter()
                .map(ComparableExpr::from)
                .eq(right.comparators.iter().map(ComparableExpr::from))
    }

    fn changed(&self, other: &Self) -> bool {
        self.label != other.label
            || match self.rule {
                Rule::SB101 => {
                    self.expression.map(ComparableExpr::from)
                        != other.expression.map(ComparableExpr::from)
                }
                Rule::SB102 | Rule::SB103 => self.changed_operator(other),
                Rule::SB104 | Rule::SB105 | Rule::SB106 => false,
            }
    }
    fn same_condition(&self, other: &Self) -> bool {
        self.label == other.label
            && self.expression.map(ComparableExpr::from)
                == other.expression.map(ComparableExpr::from)
    }

    fn preview(&self, source: &str) -> Option<String> {
        Some(Self::expression_preview(self.expression?, source))
    }

    fn expression_preview(expr: &Expr, source: &str) -> String {
        let text = &source[expr.range()];
        let mut chars = text.chars();
        let mut preview: String = chars.by_ref().take(90).collect();
        if chars.next().is_some() {
            preview.push('…');
        }
        preview.escape_debug().to_string()
    }

    fn describe(&self, source: &str) -> String {
        match self.preview(source) {
            Some(preview) => format!("{} {preview}", self.label),
            None => self.label.to_owned(),
        }
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    scope: String,
    callee: String,
}

struct Call<'a> {
    awaited: bool,
    retry: Option<&'a str>,
    parameters: Option<&'a ruff_python_ast::Parameters>,
    delegated: bool,
    assigned: bool,
    expr: &'a Expr,
    direct: bool,
    line: usize,
    context: Vec<Frame<'a>>,
}

type Calls<'a> = BTreeMap<Key, Vec<Call<'a>>>;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Strict,
    Expanded,
    All,
    Focus,
}

#[derive(Default)]
pub struct Report {
    pub mode: Mode,
    pub findings: Vec<Finding>,
    pub files: usize,
    pub paired: usize,
    pub before: usize,
    pub after: usize,
}

// A retained first operand gives a concrete test for a new short circuit.
fn extended_guard(short: &Frame<'_>, long: &Frame<'_>) -> Option<BoolOp> {
    let (Some(test), Some(Expr::BoolOp(operation))) = (short.expression, long.expression) else {
        return None;
    };
    let first = operation.values.first()?;
    (short.label == long.label && ComparableExpr::from(test) == ComparableExpr::from(first))
        .then_some(operation.op)
}

fn prints_diagnostic(expr: &Expr) -> bool {
    let Expr::Call(call) = expr else { return false };
    matches!(call.func.as_ref(), Expr::Name(name) if name.id == "print")
        && call.arguments.keywords.iter().any(|keyword| {
            keyword.arg.as_deref() == Some("file")
                && matches!(&keyword.value, Expr::Attribute(attr) if attr.attr.as_str() == "stderr"
                    && matches!(attr.value.as_ref(), Expr::Name(name) if name.id == "sys"))
        })
}

fn focus_guard(
    from: &[Frame<'_>],
    to: &[Frame<'_>],
    previous: &Call<'_>,
    current: &Call<'_>,
) -> Option<&'static str> {
    if from.len() == to.len() {
        for (old, new) in from.iter().zip(to) {
            if let Some(op) = extended_guard(old, new).or_else(|| extended_guard(new, old)) {
                return Some(match op {
                    BoolOp::Or => {
                        "Test with the first condition false and the added or removed alternative true."
                    }
                    BoolOp::And => {
                        "Test with the first condition true and the added or removed requirement false."
                    }
                });
            }
            if old.changed_operator(new)
                || (old.label != new.label
                    && old.expression.map(ComparableExpr::from)
                        == new.expression.map(ComparableExpr::from))
            {
                return Some(Rule::SB102.advice(from, to));
            }
        }
        return None;
    }
    if prints_diagnostic(previous.expr) && prints_diagnostic(current.expr) {
        return None;
    }
    let (short, long) = if from.len() < to.len() {
        (from, to)
    } else {
        (to, from)
    };
    if short.is_empty()
        && long.len() == 1
        && matches!(long[0].expression, Some(Expr::Name(_) | Expr::Attribute(_)))
    {
        return Some(
            "Toggle the guard and check whether the call still runs on the intended path.",
        );
    }
    // Prioritize a single added/removed gate, or a previously unguarded operation.
    if (short.is_empty() || long.len() == short.len() + 1)
        && previous.direct
        && current.direct
        && ComparableExpr::from(previous.expr) == ComparableExpr::from(current.expr)
    {
        return Some("Check whether the same operation should run on both paths.");
    }
    None
}

// Exact expression matches survive edits to whitespace and call order. Never
// break ties by source order, even when the two groups have equal length.
fn distinctive<'a>(calls: &'a [Call<'a>]) -> HashMap<ComparableExpr<'a>, Option<&'a Call<'a>>> {
    let mut unique = HashMap::new();
    for call in calls {
        unique
            .entry(ComparableExpr::from(call.expr))
            .and_modify(|entry| *entry = None)
            .or_insert(Some(call));
    }
    unique
}

fn pairs<'a>(
    key: &Key,
    base: &'a Calls<'a>,
    head: &'a Calls<'a>,
) -> Vec<(&'a Call<'a>, &'a Call<'a>)> {
    let (Some(old), Some(new)) = (base.get(key), head.get(key)) else {
        return vec![];
    };
    let (old, new) = (old.as_slice(), new.as_slice());
    if let ([previous], [current]) = (old, new) {
        // A helper extraction can leave an unrelated call with the same name.
        let elsewhere = |calls: &Calls<'_>, expr: &Expr| {
            calls.iter().any(|(other, sites)| {
                other.scope != key.scope
                    && other.callee == key.callee
                    && sites
                        .iter()
                        .any(|site| ComparableExpr::from(site.expr) == ComparableExpr::from(expr))
            })
        };
        if ComparableExpr::from(previous.expr) != ComparableExpr::from(current.expr)
            && ((elsewhere(head, previous.expr) && !elsewhere(base, previous.expr))
                || (elsewhere(base, current.expr) && !elsewhere(head, current.expr)))
        {
            return vec![];
        }
        return vec![(previous, current)];
    }
    if let ([_, previous], [_, current]) = (old, new)
        && previous.retry.is_some()
        && previous.retry == current.retry
        && ComparableExpr::from(previous.expr) == ComparableExpr::from(current.expr)
    {
        return vec![(previous, current)];
    }
    let previous = distinctive(old);
    let current = distinctive(new);
    new.iter()
        .filter_map(|call| {
            let key = ComparableExpr::from(call.expr);
            let matched = (*previous.get(&key)?)?;
            current.get(&key)?.map(|other| (matched, other))
        })
        .collect()
}
#[derive(Serialize)]
pub struct Finding {
    code: Rule,
    scope: String,
    callee: String,
    before: Location,
    after: Location,
    advice: String,
    #[serde(skip)]
    pending: Option<defensive::Translation>,
    #[serde(skip)]
    offset: TextSize,
    #[serde(skip)]
    change: Change,
}

#[derive(Serialize)]
struct Change {
    before: Vec<Boundary>,
    after: Vec<Boundary>,
}

#[derive(PartialEq, Eq, Hash, Serialize)]
struct Boundary {
    #[serde(skip)]
    offset: TextSize,
    line: usize,
    text: String,
}

fn changed_frames<'s, 'a>(
    from: &'s [Frame<'a>],
    to: &'s [Frame<'a>],
) -> (&'s [Frame<'a>], &'s [Frame<'a>]) {
    // Shared outer and inner conditions aren't part of the edit. The
    // source locations distinguish independent edits with the same text.
    let outer = from
        .iter()
        .zip(to)
        .take_while(|(a, b)| a.same_condition(b))
        .count();
    let from = &from[outer..];
    let to = &to[outer..];
    let inner = from
        .iter()
        .rev()
        .zip(to.iter().rev())
        .take_while(|(a, b)| a.same_condition(b))
        .count();
    (&from[..from.len() - inner], &to[..to.len() - inner])
}

impl Change {
    fn new(before: &Source, after: &Source, from: &[Frame<'_>], to: &[Frame<'_>]) -> Self {
        let boundaries = |source: &Source, frames: &[Frame<'_>]| {
            frames
                .iter()
                .map(|frame| Boundary {
                    offset: frame.offset,
                    line: frame.line,
                    text: if frame.rule == Rule::SB102 {
                        // Both outcomes belong to the same branch site.
                        frame.preview(&source.text).unwrap_or_default()
                    } else {
                        frame.describe(&source.text)
                    },
                })
                .collect()
        };
        Self {
            before: boundaries(before, from),
            after: boundaries(after, to),
        }
    }
}

#[derive(Serialize)]
pub struct ReviewItem<'a> {
    #[serde(flatten)]
    primary: &'a Finding,
    change: &'a Change,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    related_calls: Vec<&'a Finding>,
}

#[derive(Serialize)]
struct Location {
    path: String,
    line: usize,
    context: Vec<String>,
}

impl Location {
    fn new(source: &Source, line: usize, frames: &[Frame<'_>]) -> Self {
        Self {
            path: source.path.clone(),
            line,
            context: frames.iter().map(|f| f.describe(&source.text)).collect(),
        }
    }
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let context = if self.context.is_empty() {
            "none".to_owned()
        } else {
            self.context.join(" > ")
        };
        write!(f, "{}:{}  {context}", self.path.escape_debug(), self.line)
    }
}

impl fmt::Display for ReviewItem<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let primary = self.primary;
        let code = primary.code;
        let label = code.label();
        let scope = &primary.scope;
        if self.related_calls.is_empty() {
            writeln!(
                f,
                "{code:?} {}() in {scope} has different {label}",
                primary.callee
            )?;
        } else {
            let count = self.related_calls.len() + 1;
            writeln!(
                f,
                "{code:?} {count} calls in {scope} have different {label}"
            )?;
        }
        for (side, path, boundaries) in [
            ("Before", &primary.before.path, &self.change.before),
            ("After", &primary.after.path, &self.change.after),
        ] {
            for boundary in boundaries {
                writeln!(
                    f,
                    "  {side} boundary  {}:{}  {}",
                    path.escape_debug(),
                    boundary.line,
                    boundary.text
                )?;
            }
        }
        if !self.related_calls.is_empty() {
            writeln!(f, "  {}()", primary.callee)?;
        }
        writeln!(
            f,
            "  Before  {}\n  After   {}",
            primary.before, primary.after
        )?;
        for call in &self.related_calls {
            writeln!(
                f,
                "  Also  {}()  {}:{} -> {}:{}",
                call.callee,
                call.before.path.escape_debug(),
                call.before.line,
                call.after.path.escape_debug(),
                call.after.line
            )?;
        }
        write!(f, "  {}", primary.advice)
    }
}

impl Report {
    pub fn items(&self, per_call: bool) -> Vec<ReviewItem<'_>> {
        let mut groups: Vec<ReviewItem<'_>> = Vec::new();
        let mut indices = HashMap::new();
        for finding in &self.findings {
            let item = ReviewItem {
                primary: finding,
                change: &finding.change,
                related_calls: Vec::new(),
            };
            if per_call {
                groups.push(item);
                continue;
            }
            let key = (
                finding.code,
                &finding.scope,
                &finding.before.path,
                &finding.after.path,
                &finding.change.before,
                &finding.change.after,
            );
            match indices.entry(key) {
                std::collections::hash_map::Entry::Occupied(entry) => {
                    let index: usize = *entry.get();
                    groups[index].related_calls.push(finding);
                }
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(groups.len());
                    groups.push(item);
                }
            }
        }
        groups
    }

    pub fn compare(
        &mut self,
        before: Source,
        after: Source,
        ignored: crate::config::Ignored,
        disabled: bool,
    ) -> Result<(), String> {
        let base = ruff_python_parser::parse_module(&before.text)
            .map_err(|e| format!("before {}: {e}", before.path))?;
        let head = ruff_python_parser::parse_module(&after.text)
            .map_err(|e| format!("after {}: {e}", after.path))?;
        let suppressions =
            crate::config::Suppressions::read(ignored, disabled, &after.text, head.tokens());
        let old = collect::calls(base.suite(), &before.text, base.tokens());
        let new = collect::calls(head.suite(), &after.text, head.tokens());
        let original_types = std::cell::LazyCell::new(|| hierarchy::Hierarchy::new(base.suite()));
        let current_types = std::cell::LazyCell::new(|| hierarchy::Hierarchy::new(head.suite()));
        self.files += 1;
        self.before += old.values().map(Vec::len).sum::<usize>();
        self.after += new.values().map(Vec::len).sum::<usize>();
        let start = self.findings.len();
        let inputs = (self.mode == Mode::Expanded)
            .then(|| arguments::Inputs::new(base.suite(), head.suite()));
        for key in new.keys() {
            for (previous, current) in pairs(key, &old, &new) {
                self.paired += 1;
                if let Some(inputs) = &inputs
                    && !suppressions.at(current.line).contains("SB106")
                    && let Some(finding) =
                        inputs.removed_filter(key, previous, current, &before, &after)
                {
                    self.findings.push(finding);
                }
                for code in [
                    Rule::SB101,
                    Rule::SB102,
                    Rule::SB103,
                    Rule::SB104,
                    Rule::SB105,
                ] {
                    let relevant = |frame: &&Frame| frame.rule == code;
                    let from: Vec<_> = previous.context.iter().filter(relevant).copied().collect();
                    let to: Vec<_> = current.context.iter().filter(relevant).copied().collect();
                    let (removed, added) = changed_frames(&from, &to);
                    if suppressions.at(current.line).contains(&format!("{code:?}")) {
                        continue;
                    }
                    if code == Rule::SB101
                        && matches!(self.mode, Mode::Strict | Mode::Expanded)
                        && !removed.is_empty()
                        && added.is_empty()
                        && extraction::preserves_handler(
                            base.suite(),
                            head.suite(),
                            key,
                            removed,
                            previous,
                            current,
                        )
                    {
                        continue;
                    }
                    let mut pending = None;
                    let mut advice = if code == Rule::SB105 {
                        if from.is_empty() == to.is_empty()
                            || ComparableExpr::from(previous.expr)
                                != ComparableExpr::from(current.expr)
                        {
                            continue;
                        }
                        code.advice(&from, &to).to_owned()
                    } else if code == Rule::SB101
                        && matches!(self.mode, Mode::Strict | Mode::Expanded)
                        && removed.len() == 1
                        && added.len() == 1
                        && let Some(message) =
                            current_types.replacement(&original_types, removed, added, self.mode)
                    {
                        message
                    } else if (matches!(self.mode, Mode::Strict | Mode::Expanded)
                        || (self.mode == Mode::Focus && code == Rule::SB102))
                        && let Some(guard) =
                            defensive::Translation::detect(removed, added, previous, current)
                    {
                        if code == Rule::SB101 && added.is_empty() && guard.changes_type() {
                            guard.removal_advice()
                        } else if let Some(message) =
                            guard.local_evidence(key, current, &new, &after.path)
                        {
                            message
                        } else {
                            pending = Some(guard);
                            String::new()
                        }
                    } else if matches!(self.mode, Mode::Strict | Mode::Expanded) {
                        let Some(advice) = selection::select(
                            self.mode,
                            code,
                            key,
                            removed,
                            added,
                            (&old, &new),
                            (previous, current),
                        ) else {
                            continue;
                        };
                        if code == Rule::SB101 {
                            defensive::handler_advice(removed, added, &before.text, &after.text)
                                .unwrap_or_else(|| advice.to_owned())
                        } else {
                            advice.to_owned()
                        }
                    } else if self.mode == Mode::Focus && code == Rule::SB102 {
                        let Some(advice) = focus_guard(&from, &to, previous, current) else {
                            continue;
                        };
                        advice.to_owned()
                    } else if from.len() != to.len()
                        || from.iter().zip(&to).any(|(a, b)| a.changed(b))
                    {
                        if code == Rule::SB101 {
                            defensive::handler_advice(removed, added, &before.text, &after.text)
                                .unwrap_or_else(|| code.advice(&from, &to).to_owned())
                        } else {
                            code.advice(&from, &to).to_owned()
                        }
                    } else {
                        continue;
                    };
                    let mut change = Change::new(&before, &after, removed, added);
                    if code == Rule::SB101
                        && matches!(self.mode, Mode::Strict | Mode::Expanded)
                        && pending.is_none()
                        && !removed.is_empty()
                    {
                        let reason = if let Some((message, test)) = fallback::explicit_check(
                            head.suite(),
                            key,
                            previous,
                            current,
                            removed,
                            added,
                        ) {
                            change.after.push(Boundary {
                                offset: test.start(),
                                line: after.text[..usize::from(test.start())]
                                    .matches('\n')
                                    .count()
                                    + 1,
                                text: format!(
                                    "if {}",
                                    Frame::expression_preview(test, &after.text)
                                ),
                            });
                            Some(message.to_owned())
                        } else if let Some(message) = local_calls::uncertain(
                            base.suite(),
                            head.suite(),
                            key,
                            (previous, current),
                            removed,
                            added,
                        ) {
                            Some(message.to_owned())
                        } else if ComparableExpr::from(previous.expr)
                            == ComparableExpr::from(current.expr)
                            && let Some(message) =
                                recovery::translations(&from, &to, base.suite(), head.suite())
                        {
                            // The retained outer handler now performs the dispatch itself.
                            change = Change::new(&before, &after, &from, &to);
                            Some(message)
                        } else {
                            None
                        };
                        if let Some(reason) = reason {
                            if self.mode == Mode::Strict {
                                continue;
                            }
                            advice = reason;
                        }
                    }
                    self.findings.push(Finding {
                        code,
                        scope: key.scope.clone(),
                        callee: key.callee.clone(),
                        before: Location::new(&before, previous.line, &from),
                        after: Location::new(&after, current.line, &to),
                        advice,
                        pending,
                        offset: current.expr.start(),
                        change,
                    });
                }
            }
        }
        self.findings[start..].sort_by_key(|f| f.offset);
        Ok(())
    }
}
