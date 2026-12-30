use super::{Call, Calls, Frame, Key, Rule};
use ruff_python_ast::token::{Token, TokenKind};
use ruff_python_ast::{
    BoolOp, ExceptHandler, Expr, Stmt, UnaryOp,
    comparable::ComparableExpr,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextSize};

pub(super) fn calls<'a>(body: &'a [Stmt], source: &str, tokens: &[Token]) -> Calls<'a> {
    let mut collector = Collector {
        finalizers: tokens
            .iter()
            .filter(|t| t.kind() == TokenKind::Finally)
            .map(Ranged::start)
            .collect(),
        retries: Default::default(),
        terminal: super::terminal::Helpers::new(body),
        scope: Vec::new(),
        direct: None,
        assignment: None,
        awaited: None,
        delegated: false,
        parameters: None,
        context: Vec::new(),
        calls: Calls::new(),
        newlines: source.match_indices('\n').map(|(index, _)| index).collect(),
    };
    collector.visit_body(body);
    collector.calls
}

struct Collector<'a> {
    finalizers: Vec<TextSize>,
    retries: std::collections::HashMap<TextSize, &'a str>,
    terminal: super::terminal::Helpers,
    parameters: Option<&'a ruff_python_ast::Parameters>,
    delegated: bool,
    assignment: Option<&'a Expr>,
    awaited: Option<&'a Expr>,
    direct: Option<&'a Expr>,
    scope: Vec<&'a str>,
    context: Vec<Frame<'a>>,
    calls: Calls<'a>,
    newlines: Vec<usize>,
}

pub(super) fn dotted_name(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Name(name) => Some(name.id.to_string()),
        Expr::Attribute(attr) => Some(format!("{}.{}", dotted_name(&attr.value)?, attr.attr)),
        _ => None,
    }
}

impl<'a> Collector<'a> {
    fn line(&self, offset: TextSize) -> usize {
        1 + self
            .newlines
            .partition_point(|index| *index < usize::from(offset))
    }

    fn push_at(
        &mut self,
        rule: Rule,
        label: &'static str,
        expression: Option<&'a Expr>,
        offset: TextSize,
    ) {
        self.context.push(Frame {
            protected: None,
            rule,
            label,
            expression,
            offset,
            line: self.line(offset),
            body: &[],
            no_return: false,
        });
    }

    fn push(&mut self, rule: Rule, label: &'static str, expression: &'a Expr) {
        self.push_at(rule, label, Some(expression), expression.start());
    }

    fn guard(&mut self, test: &'a Expr, truth: bool) {
        if let Expr::UnaryOp(unary) = test
            && unary.op == UnaryOp::Not
        {
            self.guard(&unary.operand, !truth);
        } else {
            self.push(Rule::SB102, if truth { "if" } else { "unless" }, test);
        }
    }

    fn record(&mut self, callee: String, expr: &'a Expr) {
        let scope = if self.scope.is_empty() {
            "<module>".to_owned()
        } else {
            self.scope.join(".")
        };
        let line = self.line(expr.start());
        self.calls
            .entry(Key { scope, callee })
            .or_default()
            .push(Call {
                awaited: self.awaited.is_some_and(|value| std::ptr::eq(value, expr)),
                retry: self.retries.get(&expr.start()).copied(),
                parameters: self.parameters,
                delegated: self.delegated
                    && self.direct.is_some_and(|value| std::ptr::eq(value, expr)),
                expr,
                assigned: self
                    .assignment
                    .is_some_and(|value| std::ptr::eq(value, expr)),
                direct: self.direct.is_some_and(|value| std::ptr::eq(value, expr)),
                line,
                context: self.context.clone(),
            });
    }
}

impl<'a> Visitor<'a> for Collector<'a> {
    fn visit_body(&mut self, body: &'a [Stmt]) {
        let depth = self.context.len();
        for window in body.windows(3) {
            if let Some((offset, name)) = retry(window) {
                self.retries.insert(offset, name);
            }
        }
        for stmt in body {
            self.visit_stmt(stmt);
            // A simple guard clause constrains the remainder of this suite.
            if let Stmt::If(branch) = stmt
                && branch.elif_else_clauses.is_empty()
                && (matches!(
                    branch.body.last(),
                    Some(Stmt::Return(_) | Stmt::Raise(_) | Stmt::Continue(_) | Stmt::Break(_))
                ) || self.terminal.ends(&branch.body, &self.scope))
            {
                self.guard(&branch.test, false);
                self.context.last_mut().unwrap().body = &branch.body;
            }
        }
        self.context.truncate(depth);
    }

    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        let depth = self.context.len();
        self.assignment = match stmt {
            Stmt::Assign(statement) => Some(&statement.value),
            Stmt::AnnAssign(statement) => statement.value.as_deref(),
            _ => None,
        };
        self.direct = match stmt {
            Stmt::Expr(statement) => Some(statement.value.as_ref()),
            Stmt::Return(statement) => statement.value.as_deref(),
            Stmt::Raise(statement) => statement.exc.as_deref(),
            _ => None,
        };
        self.delegated = matches!(self.direct, Some(Expr::YieldFrom(_)));
        self.direct = match self.direct {
            Some(Expr::YieldFrom(value)) => Some(&value.value),
            Some(Expr::Yield(value)) => value.value.as_deref(),
            other => other,
        };
        if let Some(Expr::Await(value)) = self.direct {
            self.direct = Some(&value.value);
        }
        match stmt {
            Stmt::FunctionDef(function) => {
                // A nested function runs at its call site, not at its definition.
                let outer = std::mem::take(&mut self.context);
                let parameters = self.parameters.replace(&function.parameters);
                self.scope.push(function.name.as_str());
                self.visit_body(&function.body);
                self.parameters = parameters;
                self.scope.pop();
                self.context = outer;
            }
            Stmt::ClassDef(class) => {
                let parameters = self.parameters.take();
                self.scope.push(class.name.as_str());
                self.visit_body(&class.body);
                self.parameters = parameters;
                self.scope.pop();
            }
            Stmt::Try(block) => {
                for ExceptHandler::ExceptHandler(handler) in &block.handlers {
                    self.push_at(
                        Rule::SB101,
                        if block.is_star { "except*" } else { "except" },
                        handler.type_.as_deref(),
                        handler.start(),
                    );
                    let frame = self.context.last_mut().unwrap();
                    frame.protected = Some(block);
                    frame.body = &handler.body;
                    frame.no_return = self.terminal.ends(&handler.body, &self.scope);
                }
                self.visit_body(&block.body);
                self.context.truncate(depth);
                // A try's own handlers do not protect its except/else/finally suites.
                for ExceptHandler::ExceptHandler(handler) in &block.handlers {
                    self.visit_body(&handler.body);
                }
                self.visit_body(&block.orelse);
                if let Some(first) = block.finalbody.first() {
                    // The last finally token before the suite excludes comments and strings.
                    let end = self.finalizers.partition_point(|pos| *pos < first.start());
                    if let Some(&offset) = self.finalizers[..end].last() {
                        self.push_at(Rule::SB105, "finally", None, offset);
                    }
                    self.visit_body(&block.finalbody);
                }
            }
            Stmt::If(branch) => {
                self.visit_expr(&branch.test);
                self.guard(&branch.test, true);
                self.visit_body(&branch.body);
                self.context.pop();
                self.guard(&branch.test, false);
                for clause in &branch.elif_else_clauses {
                    if let Some(test) = &clause.test {
                        self.visit_expr(test);
                        self.guard(test, true);
                        self.visit_body(&clause.body);
                        self.context.pop();
                        self.guard(test, false);
                    } else {
                        self.visit_body(&clause.body);
                    }
                }
            }
            Stmt::For(block) => {
                self.visit_expr(&block.iter);
                self.push(
                    Rule::SB103,
                    if block.is_async {
                        "async for over"
                    } else {
                        "for over"
                    },
                    &block.iter,
                );
                self.visit_body(&block.body);
                self.context.truncate(depth);
                self.visit_body(&block.orelse);
            }
            Stmt::While(block) => {
                self.push(Rule::SB103, "while", &block.test);
                self.visit_expr(&block.test);
                self.visit_body(&block.body);
                self.context.truncate(depth);
                self.visit_body(&block.orelse);
            }
            Stmt::With(block) => {
                for item in &block.items {
                    self.visit_expr(&item.context_expr);
                    self.push(
                        Rule::SB104,
                        if block.is_async { "async with" } else { "with" },
                        &item.context_expr,
                    );
                }
                self.visit_body(&block.body);
            }
            Stmt::TypeAlias(_) => {}
            _ => visitor::walk_stmt(self, stmt),
        }
        self.context.truncate(depth);
    }

    fn visit_annotation(&mut self, _: &'a Expr) {}

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Await(wait) => {
                let outer = self.awaited.replace(&wait.value);
                self.visit_expr(&wait.value);
                self.awaited = outer;
                return;
            }
            Expr::Lambda(_)
            | Expr::Generator(_)
            | Expr::ListComp(_)
            | Expr::DictComp(_)
            | Expr::SetComp(_) => return,
            Expr::If(branch) => {
                self.visit_expr(&branch.test);
                self.guard(&branch.test, true);
                self.visit_expr(&branch.body);
                self.context.pop();
                self.guard(&branch.test, false);
                self.visit_expr(&branch.orelse);
                self.context.pop();
                return;
            }
            Expr::BoolOp(operation) => {
                let depth = self.context.len();
                for value in &operation.values {
                    self.visit_expr(value);
                    self.guard(value, operation.op == BoolOp::And);
                }
                self.context.truncate(depth);
                return;
            }
            Expr::Call(call) => {
                if let Some(name) = dotted_name(&call.func) {
                    self.record(name, expr);
                }
            }
            _ => {}
        }
        visitor::walk_expr(self, expr);
    }
}

// Distinguish the repeated call from the initial attempt by its loop position.
fn retry(body: &[Stmt]) -> Option<(TextSize, &str)> {
    let [Stmt::Assign(first), Stmt::While(block), Stmt::If(fallback)] = body else {
        return None;
    };
    let Stmt::Assign(last) = block.body.last()? else {
        return None;
    };
    let ([Expr::Name(a)], [Expr::Name(b)]) = (first.targets.as_slice(), last.targets.as_slice())
    else {
        return None;
    };
    if a.id != b.id
        || !matches!(last.value.as_ref(), Expr::Call(_))
        || ComparableExpr::from(first.value.as_ref()) != ComparableExpr::from(last.value.as_ref())
    {
        return None;
    }
    let test = match block.test.as_ref() {
        Expr::BoolOp(op) if op.op == BoolOp::And => op.values.first()?,
        other => other,
    };
    (ComparableExpr::from(test) == ComparableExpr::from(fallback.test.as_ref()))
        .then_some((last.value.start(), a.id.as_str()))
}
