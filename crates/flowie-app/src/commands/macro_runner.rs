//! Reentrant macro executor supporting variable binding/substitution, single-step
//! undo collapsing, atomic error rollback, and recursion depth guards.

use std::collections::HashMap;

use gpui::{App, Window};
use serde_json::Value;

use crate::commands::{CommandHost, CommandOutput, CommandRegistry};
use flowie_ui::command_schema::{CommandArgs, MacroErrorPolicy, MacroSpec, UndoGroupPolicy};

/// Upper bound on nested macro / script -> command dispatches.
pub const MAX_DISPATCH_DEPTH: usize = 16;

#[derive(Default, Debug)]
pub struct MacroScope {
    vars: HashMap<String, CommandOutput>,
}

impl MacroScope {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bind(&mut self, name: impl Into<String>, value: CommandOutput) {
        self.vars.insert(name.into(), value);
    }

    pub fn get(&self, name: &str) -> Option<&CommandOutput> {
        self.vars.get(name)
    }

    /// Recursively resolve `$var` and `${var}` placeholders inside `args`.
    pub fn resolve_args(&self, args: &CommandArgs) -> Result<CommandArgs, String> {
        self.resolve_value(args)
    }

    pub fn resolve_value(&self, val: &Value) -> Result<Value, String> {
        match val {
            Value::Null | Value::Bool(_) | Value::Number(_) => Ok(val.clone()),
            Value::String(s) => self.resolve_string(s),
            Value::Array(arr) => {
                let mut out = Vec::with_capacity(arr.len());
                for item in arr {
                    out.push(self.resolve_value(item)?);
                }
                Ok(Value::Array(out))
            }
            Value::Object(map) => {
                let mut out = serde_json::Map::with_capacity(map.len());
                for (k, v) in map {
                    out.insert(k.clone(), self.resolve_value(v)?);
                }
                Ok(Value::Object(out))
            }
        }
    }

    fn resolve_string(&self, raw: &str) -> Result<Value, String> {
        if let Some(name) = exact_var_reference(raw) {
            let output = self.vars.get(name).ok_or_else(|| format!("undefined macro variable `${name}`"))?;
            return Ok(output.as_json_value());
        }
        if !raw.contains('$') {
            return Ok(Value::String(raw.to_string()));
        }
        let mut out = String::with_capacity(raw.len());
        let mut chars = raw.char_indices().peekable();
        while let Some((idx, ch)) = chars.next() {
            if ch != '$' {
                out.push(ch);
                continue;
            }
            if chars.peek().is_some_and(|&(_, next)| next == '$') {
                chars.next();
                out.push('$');
                continue;
            }
            let name = if chars.peek().is_some_and(|&(_, next)| next == '{') {
                chars.next();
                let start = idx + 2;
                let mut end = start;
                let mut closed = false;
                for (i, c) in chars.by_ref() {
                    if c == '}' {
                        end = i;
                        closed = true;
                        break;
                    }
                }
                if !closed {
                    return Err(format!("unclosed variable interpolation in `{raw}`"));
                }
                &raw[start..end]
            } else {
                let start = idx + 1;
                let mut end = start;
                while let Some(&(i, c)) = chars.peek() {
                    if c.is_ascii_alphanumeric() || c == '_' {
                        end = i + c.len_utf8();
                        chars.next();
                    } else {
                        break;
                    }
                }
                if end == start {
                    out.push('$');
                    continue;
                }
                &raw[start..end]
            };
            let output = self.vars.get(name).ok_or_else(|| format!("undefined macro variable `${name}`"))?;
            match output.as_json_value() {
                Value::Null => {}
                Value::String(s) => out.push_str(&s),
                other => out.push_str(&other.to_string()),
            }
        }
        Ok(Value::String(out))
    }
}

fn exact_var_reference(raw: &str) -> Option<&str> {
    if let Some(rest) = raw.strip_prefix("${").and_then(|s| s.strip_suffix('}')) {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Some(rest);
        }
        return None;
    }
    if let Some(rest) = raw.strip_prefix('$') {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Some(rest);
        }
    }
    None
}

pub struct MacroRunner;

impl MacroRunner {
    pub fn run(
        spec: &MacroSpec,
        registry: &CommandRegistry,
        host: &mut dyn CommandHost,
        window: &mut Window,
        cx: &mut App,
        depth: usize,
    ) -> Result<CommandOutput, String> {
        if depth >= MAX_DISPATCH_DEPTH {
            return Err(format!("dispatch recursion limit ({MAX_DISPATCH_DEPTH}) exceeded"));
        }

        let single_tx = spec.undo_group == UndoGroupPolicy::SingleStep || spec.on_error == MacroErrorPolicy::RollbackAll;
        let before_caret = host.current_caret(cx);
        // A step may switch pages (What's New has its own session), so the transaction is
        // finished on the session it began on, never on whichever is active at the end.
        let tx = single_tx.then(|| {
            let session = host.active_session(cx);
            let token = session.update(cx, |session, _| session.begin_transaction());
            (session, token)
        });

        let mut scope = MacroScope::new();
        let mut last = CommandOutput::Void;
        let mut failed: Option<String> = None;

        for step in &spec.steps {
            let Some(cmd) = registry.get(&step.id) else {
                let err = format!("unknown command `{}` in macro", step.id);
                if matches!(spec.on_error, MacroErrorPolicy::Continue) {
                    failed.get_or_insert(err);
                    continue;
                }
                failed = Some(err);
                break;
            };
            let resolved_args = match scope.resolve_args(&step.args) {
                Ok(a) => a,
                Err(err) => {
                    if matches!(spec.on_error, MacroErrorPolicy::Continue) {
                        failed.get_or_insert(err);
                        continue;
                    }
                    failed = Some(err);
                    break;
                }
            };
            let state = (cmd.evaluate)(host, &resolved_args, cx);
            if !state.enabled {
                let err = format!("command `{}` is not enabled in this context", step.id);
                if matches!(spec.on_error, MacroErrorPolicy::Continue) {
                    failed.get_or_insert(err);
                    continue;
                }
                failed = Some(err);
                break;
            }
            match (cmd.run)(host, &resolved_args, window, cx) {
                Ok(out) => {
                    if let Some(var) = &step.bind_output {
                        scope.bind(var.clone(), out.clone());
                    }
                    last = out;
                }
                Err(err) => {
                    if matches!(spec.on_error, MacroErrorPolicy::Continue) {
                        failed.get_or_insert(err);
                        continue;
                    }
                    failed = Some(err);
                    break;
                }
            }
        }

        let rollback = failed.is_some() && spec.on_error == MacroErrorPolicy::RollbackAll;
        if let Some((session, token)) = tx {
            // The caret belongs to the active page; only keep it if that page edits this session.
            let after_caret = (host.active_session(cx) == session).then(|| host.current_caret(cx)).flatten();
            session.update(cx, |session, cx| session.finish_transaction(token, rollback, before_caret, after_caret, true, true, cx))?;
        }

        match failed {
            Some(err) => Err(err),
            None => Ok(last),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MacroScope, MAX_DISPATCH_DEPTH};
    use crate::commands::CommandOutput;
    use flowie_doc::Workspace;
    use serde_json::json;

    #[test]
    fn macro_scope_substitutes_exact_and_interpolated_variables() {
        let mut scope = MacroScope::new();
        let title = "weekly-review";
        scope.bind("title", CommandOutput::Text(title.into()));
        scope.bind("flag", CommandOutput::Bool(true));

        let resolved = scope
            .resolve_args(&json!({
                "exact": "$title",
                "braced": "Plan: ${title}",
                "flag": "$flag",
                "escaped": "$$literal",
                "nested": ["$title", {"x": "${title}!"}]
            }))
            .unwrap();

        assert_eq!(
            resolved,
            json!({
                "exact": "weekly-review",
                "braced": "Plan: weekly-review",
                "flag": true,
                "escaped": "$literal",
                "nested": ["weekly-review", {"x": "weekly-review!"}]
            })
        );
    }

    #[test]
    fn macro_scope_rejects_missing_variable() {
        let scope = MacroScope::new();
        let err = scope.resolve_args(&json!({ "id": "$missing" })).unwrap_err();
        assert!(err.contains("missing"));
    }

    #[test]
    fn manual_transactions_collapse_to_single_undo_and_support_rollback_all() {
        let mut ws = Workspace::new(flowie_core::Tree::new());
        let token = ws.begin_manual_transaction();
        let a = ws.tree.create_at(flowie_core::ROOT, 0, "first");
        let b = ws.tree.create_at(flowie_core::ROOT, 1, "second");
        assert!(ws.finish_manual_transaction(token, false, None, None));
        assert_eq!(ws.tree.children(flowie_core::ROOT), &[a, b]);
        assert!(ws.undo().is_some());
        assert!(ws.tree.children(flowie_core::ROOT).is_empty());

        let token2 = ws.begin_manual_transaction();
        ws.tree.create_at(flowie_core::ROOT, 0, "rolled-back");
        assert!(ws.finish_manual_transaction(token2, true, None, None));
        assert!(ws.tree.children(flowie_core::ROOT).is_empty());
        assert_eq!(MAX_DISPATCH_DEPTH, 16);
    }
}
