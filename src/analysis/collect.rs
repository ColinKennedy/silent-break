use super::{Call, Calls, Frame, Key, Rule};
use ruff_python_ast::{
    BoolOp, ExceptHandler, Expr, Stmt, UnaryOp,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged;

pub(super) fn calls<'a>(body: &'a [Stmt], source: &str) -> Calls<'a> {
    let mut collector = Collector {
        scope: Vec::new(),
        context: Vec::new(),
        calls: Calls::new(),
        newlines: source.match_indices('\n').map(|(index, _)| index).collect(),
    };
    collector.visit_body(body);
    collector.calls
}

struct Collector<'a> {
    scope: Vec<&'a str>,
    context: Vec<Frame<'a>>,
    calls: Calls<'a>,
    newlines: Vec<usize>,
}

fn dotted_name(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Name(name) => Some(name.id.to_string()),
        Expr::Attribute(attr) => Some(format!("{}.{}", dotted_name(&attr.value)?, attr.attr)),
        _ => None,
    }
}

impl<'a> Collector<'a> {
    fn push(&mut self, rule: Rule, label: &'static str, expression: Option<&'a Expr>) {
        self.context.push(Frame {
            rule,
            label,
            expression,
        });
    }

    fn guard(&mut self, test: &'a Expr, truth: bool) {
        if let Expr::UnaryOp(unary) = test
            && unary.op == UnaryOp::Not
        {
            self.guard(&unary.operand, !truth);
        } else {
            self.push(Rule::WC102, if truth { "if" } else { "unless" }, Some(test));
        }
    }

    fn record(&mut self, callee: String, expr: &'a Expr) {
        let scope = if self.scope.is_empty() {
            "<module>".to_owned()
        } else {
            self.scope.join(".")
        };
        let offset = usize::from(expr.start());
        let line = 1 + self.newlines.partition_point(|index| *index < offset);
        self.calls
            .entry(Key { scope, callee })
            .or_default()
            .push(Call {
                expr,
                line,
                context: self.context.clone(),
            });
    }
}

impl<'a> Visitor<'a> for Collector<'a> {
    fn visit_body(&mut self, body: &'a [Stmt]) {
        let depth = self.context.len();
        for stmt in body {
            self.visit_stmt(stmt);
            // A simple guard clause constrains the remainder of this suite.
            if let Stmt::If(branch) = stmt
                && branch.elif_else_clauses.is_empty()
                && matches!(
                    branch.body.last(),
                    Some(Stmt::Return(_) | Stmt::Raise(_) | Stmt::Continue(_) | Stmt::Break(_))
                )
            {
                self.guard(&branch.test, false);
            }
        }
        self.context.truncate(depth);
    }

    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        let depth = self.context.len();
        match stmt {
            Stmt::FunctionDef(function) => {
                // A nested function runs at its call site, not at its definition.
                let outer = std::mem::take(&mut self.context);
                self.scope.push(function.name.as_str());
                self.visit_body(&function.body);
                self.scope.pop();
                self.context = outer;
            }
            Stmt::ClassDef(class) => {
                self.scope.push(class.name.as_str());
                self.visit_body(&class.body);
                self.scope.pop();
            }
            Stmt::Try(block) => {
                for ExceptHandler::ExceptHandler(handler) in &block.handlers {
                    self.push(
                        Rule::WC101,
                        if block.is_star { "except*" } else { "except" },
                        handler.type_.as_deref(),
                    );
                }
                self.visit_body(&block.body);
                self.context.truncate(depth);
                // A try's own handlers do not protect its except/else/finally suites.
                for ExceptHandler::ExceptHandler(handler) in &block.handlers {
                    self.visit_body(&handler.body);
                }
                self.visit_body(&block.orelse);
                self.visit_body(&block.finalbody);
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
                    Rule::WC103,
                    if block.is_async {
                        "async for over"
                    } else {
                        "for over"
                    },
                    Some(&block.iter),
                );
                self.visit_body(&block.body);
                self.context.truncate(depth);
                self.visit_body(&block.orelse);
            }
            Stmt::While(block) => {
                self.push(Rule::WC103, "while", Some(&block.test));
                self.visit_expr(&block.test);
                self.visit_body(&block.body);
                self.context.truncate(depth);
                self.visit_body(&block.orelse);
            }
            Stmt::With(block) => {
                for item in &block.items {
                    self.visit_expr(&item.context_expr);
                    self.push(
                        Rule::WC104,
                        if block.is_async { "async with" } else { "with" },
                        Some(&item.context_expr),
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
