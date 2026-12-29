//! Compare the conditions around unambiguous calls in the same lexical scope.
mod collect;

use crate::Source;
use ruff_python_ast::{Expr, comparable::ComparableExpr};
use ruff_text_size::Ranged;
use serde::Serialize;
use std::{collections::BTreeMap, fmt};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Rule {
    SB101,
    SB102,
    SB103,
    SB104,
}

impl Rule {
    fn advice(self, from: &[Frame], to: &[Frame]) -> &'static str {
        match self {
            Self::SB101 if from.is_empty() => {
                "Make this call raise a matching exception. If it should still propagate, keep the call outside the protected block and test the original fallback separately."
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
            Self::SB104 => {
                "Check whether the context should be active during this call. Test resource state and cleanup when the call fails."
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Frame<'a> {
    rule: Rule,
    label: &'static str,
    expression: Option<&'a Expr>,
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
                Rule::SB104 => false,
            }
    }
    fn describe(&self, source: &str) -> String {
        let Some(expr) = self.expression else {
            return self.label.to_owned();
        };
        let text = &source[expr.range()];
        let mut preview: String = text.chars().take(90).collect();
        if preview.len() < text.len() {
            preview.push('…');
        }
        format!("{} {}", self.label, preview.escape_debug())
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    scope: String,
    callee: String,
}

struct Call<'a> {
    expr: &'a Expr,
    line: usize,
    context: Vec<Frame<'a>>,
}

type Calls<'a> = BTreeMap<Key, Vec<Call<'a>>>;

#[derive(Default)]
pub struct Report {
    pub findings: Vec<Finding>,
    pub files: usize,
    pub paired: usize,
    pub before: usize,
    pub after: usize,
}

// Exact expression matches survive edits to whitespace and call order. Never
// break ties by source order, even when the two groups have equal length.
fn distinctive<'a>(
    calls: &'a [Call<'a>],
) -> std::collections::HashMap<ComparableExpr<'a>, Option<&'a Call<'a>>> {
    let mut unique = std::collections::HashMap::new();
    for call in calls {
        unique
            .entry(ComparableExpr::from(call.expr))
            .and_modify(|entry| *entry = None)
            .or_insert(Some(call));
    }
    unique
}

fn pairs<'a>(old: &'a [Call<'a>], new: &'a [Call<'a>]) -> Vec<(&'a Call<'a>, &'a Call<'a>)> {
    if let ([previous], [current]) = (old, new) {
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
    advice: &'static str,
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

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self.code {
            Rule::SB101 => "exception handlers",
            Rule::SB102 => "branch conditions",
            Rule::SB103 => "enclosing loops",
            Rule::SB104 => "active context managers",
        };
        let code = self.code;
        write!(
            f,
            "{code:?} {}() in {} has different {label}\n  Before  {}\n  After   {}\n  {}",
            self.callee, self.scope, self.before, self.after, self.advice
        )
    }
}

impl Report {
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
        let old = collect::calls(base.suite(), &before.text);
        let new = collect::calls(head.suite(), &after.text);
        self.files += 1;
        self.before += old.values().map(Vec::len).sum::<usize>();
        self.after += new.values().map(Vec::len).sum::<usize>();
        let start = self.findings.len();
        for (key, group) in new {
            let Some(previous_group) = old.get(&key) else {
                continue;
            };
            for (previous, current) in pairs(previous_group, &group) {
                self.paired += 1;
                for code in [Rule::SB101, Rule::SB102, Rule::SB103, Rule::SB104] {
                    let relevant = |frame: &&Frame| frame.rule == code;
                    let from: Vec<_> = previous.context.iter().filter(relevant).copied().collect();
                    let to: Vec<_> = current.context.iter().filter(relevant).copied().collect();
                    if from.len() != to.len() || from.iter().zip(&to).any(|(a, b)| a.changed(b)) {
                        if suppressions.at(current.line).contains(&format!("{code:?}")) {
                            continue;
                        }
                        self.findings.push(Finding {
                            code,
                            scope: key.scope.clone(),
                            callee: key.callee.clone(),
                            before: Location::new(&before, previous.line, &from),
                            after: Location::new(&after, current.line, &to),
                            advice: code.advice(&from, &to),
                        });
                    }
                }
            }
        }
        self.findings[start..].sort_by_key(|f| f.after.line);
        Ok(())
    }
}
