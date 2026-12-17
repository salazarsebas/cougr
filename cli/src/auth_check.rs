//! Static heuristic for state-writing contract entrypoints without address auth.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use syn::visit::{self, Visit};
use syn::{Expr, ExprCall, ExprMethodCall, FnArg, ImplItem, Item, ItemImpl, Pat, Type, Visibility};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub file: String,
    pub function: String,
    pub line: usize,
}

impl Finding {
    pub fn display(&self) -> String {
        format!(
            "{}:{}: {} may write state without authenticating its Address",
            self.file, self.line, self.function
        )
    }
}

fn path_name(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
        Expr::Reference(r) => path_name(&r.expr),
        Expr::Paren(p) => path_name(&p.expr),
        Expr::Group(g) => path_name(&g.expr),
        _ => None,
    }
}

fn is_address(ty: &Type) -> bool {
    match ty {
        Type::Path(p) => p.path.segments.last().is_some_and(|s| s.ident == "Address"),
        Type::Reference(r) => is_address(&r.elem),
        Type::Paren(p) => is_address(&p.elem),
        Type::Group(g) => is_address(&g.elem),
        _ => false,
    }
}

fn arg_name(arg: &FnArg) -> Option<String> {
    match arg {
        FnArg::Typed(p) if is_address(&p.ty) => match &*p.pat {
            Pat::Ident(i) => Some(i.ident.to_string()),
            _ => None,
        },
        _ => None,
    }
}

#[derive(Default)]
struct Effects {
    authenticated: Vec<String>,
    storage_key_names: Vec<String>,
    helper_calls: Vec<(String, Vec<Option<String>>)>,
    direct_storage_write: bool,
}

struct EffectVisitor<'a> {
    effects: &'a mut Effects,
}

impl<'ast> Visit<'ast> for EffectVisitor<'_> {
    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        let method = node.method.to_string();

        if method == "require_auth" || method == "require_auth_for_args" {
            if let Some(name) = path_name(&node.receiver) {
                self.effects.authenticated.push(name);
            }
        }

        if method == "set" {
            let receiver = quote::ToTokens::to_token_stream(&node.receiver).to_string();
            if receiver.contains("storage")
                || receiver.contains("persistent")
                || receiver.contains("temporary")
                || receiver.contains("instance")
            {
                self.effects.direct_storage_write = true;
                if let Some(Expr::Reference(r)) = node.args.first() {
                    if let Some(name) = path_name(&r.expr) {
                        self.effects.storage_key_names.push(name);
                    }
                } else if let Some(first) = node.args.first() {
                    if let Some(name) = path_name(first) {
                        self.effects.storage_key_names.push(name);
                    }
                }
            }
        }

        visit::visit_expr_method_call(self, node);
    }

    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        if let Expr::Path(p) = &*node.func {
            if let Some(segment) = p.path.segments.last() {
                let name = segment.ident.to_string();
                let args = node.args.iter().map(path_name).collect();
                self.effects.helper_calls.push((name, args));
            }
        }
        visit::visit_expr_call(self, node);
    }
}

fn function_effects(block: &syn::Block) -> Effects {
    let mut effects = Effects::default();
    EffectVisitor {
        effects: &mut effects,
    }
    .visit_block(block);
    effects
}

fn has_allow_comment(source: &str, line: usize) -> bool {
    let lines: Vec<&str> = source.lines().collect();
    if line == 0 || line > lines.len() {
        return false;
    }
    let start = line.saturating_sub(3);
    lines[start..line - 1]
        .iter()
        .rev()
        .take_while(|l| {
            let t = l.trim();
            t.starts_with("///") || t.starts_with("//") || t.is_empty()
        })
        .any(|l| {
            let t = l.trim();
            if let Some((_, reason)) = t.split_once("cougr:allow-unauthenticated-state-write") {
                let reason = reason.trim().trim_start_matches('-').trim();
                !reason.is_empty()
            } else {
                false
            }
        })
}

fn collect_helper_writes(file: &syn::File) -> HashMap<String, Vec<String>> {
    let mut helpers = HashMap::new();

    for item in &file.items {
        let function = match item {
            Item::Fn(f) => Some(f),
            Item::Impl(i) => {
                // Private methods can be storage helpers too.
                for member in &i.items {
                    if let ImplItem::Fn(f) = member {
                        let effects = function_effects(&f.block);
                        if effects.direct_storage_write {
                            let key_names: Vec<String> = effects.storage_key_names;
                            helpers.insert(f.sig.ident.to_string(), key_names);
                        }
                    }
                }
                None
            }
            _ => None,
        };

        if let Some(f) = function {
            let effects = function_effects(&f.block);
            if effects.direct_storage_write {
                helpers.insert(f.sig.ident.to_string(), effects.storage_key_names);
            }
        }
    }
    helpers
}

fn inspect_impl(
    item: &ItemImpl,
    source: &str,
    relative_file: &str,
    helpers: &HashMap<String, Vec<String>>,
    findings: &mut Vec<Finding>,
) {
    for member in &item.items {
        let ImplItem::Fn(function) = member else {
            continue;
        };
        if !matches!(function.vis, Visibility::Public(_)) {
            continue;
        }

        let addresses: Vec<String> = function.sig.inputs.iter().filter_map(arg_name).collect();
        if addresses.is_empty() {
            continue;
        }

        let effects = function_effects(&function.block);
        let mut written_addresses = Vec::new();

        if effects.direct_storage_write {
            let matched_keys: Vec<String> = effects
                .storage_key_names
                .iter()
                .filter(|name| addresses.contains(name))
                .cloned()
                .collect();

            if matched_keys.is_empty() {
                written_addresses.extend(addresses.iter().cloned());
            } else {
                written_addresses.extend(matched_keys);
            }
        }

        for (helper, args) in &effects.helper_calls {
            // save_world is generated by impl_soroban_game!, so its
            // storage write is not visible in the parsed source file.
            if helper == "save_world" {
                written_addresses.extend(addresses.iter().cloned());
                continue;
            }

            if let Some(key_names) = helpers.get(helper) {
                let mut matched_address = false;

                for key in key_names {
                    if let Some(index) = args.iter().position(|arg| arg.as_deref() == Some(key)) {
                        if let Some(Some(address)) = args.get(index) {
                            if addresses.contains(address) {
                                written_addresses.push(address.clone());
                                matched_address = true;
                            }
                        }
                    }
                }

                // Conservatively associate this helper call with Address
                // arguments when its storage key cannot be mapped.
                if !matched_address {
                    written_addresses.extend(
                        args.iter()
                            .filter_map(Clone::clone)
                            .filter(|arg| addresses.contains(arg)),
                    );
                }
            }
        }

        // A storage write with an unidentifiable key is conservatively
        // associated with all Address parameters.
        if effects.direct_storage_write && written_addresses.is_empty() {
            written_addresses.extend(addresses.iter().cloned());
        }

        written_addresses.sort();
        written_addresses.dedup();

        let unauthenticated: Vec<String> = written_addresses
            .into_iter()
            .filter(|name| !effects.authenticated.contains(name))
            .collect();

        if unauthenticated.is_empty() {
            continue;
        }

        let line = function.sig.ident.span().start().line;
        if has_allow_comment(source, line) {
            continue;
        }

        findings.push(Finding {
            file: relative_file.to_string(),
            function: function.sig.ident.to_string(),
            line,
        });
    }
}

fn inspect_file(path: &Path, base: &Path, findings: &mut Vec<Finding>) {
    let Ok(source) = fs::read_to_string(path) else {
        return;
    };
    let Ok(parsed) = syn::parse_file(&source) else {
        return;
    };

    let relative = path
        .strip_prefix(base)
        .unwrap_or(path)
        .display()
        .to_string();
    let helpers = collect_helper_writes(&parsed);

    for item in &parsed.items {
        if let Item::Impl(item_impl) = item {
            if item_impl
                .attrs
                .iter()
                .any(|a| a.path().is_ident("contractimpl"))
            {
                inspect_impl(item_impl, &source, &relative, &helpers, findings);
            }
        }
    }
}

fn visit_rs_files(dir: &Path, base: &Path, findings: &mut Vec<Finding>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path
                .file_name()
                .is_some_and(|n| n == "target" || n == ".git")
            {
                continue;
            }
            visit_rs_files(&path, base, findings);
        } else if path.extension().is_some_and(|e| e == "rs") {
            inspect_file(&path, base, findings);
        }
    }
}

/// Scan an example directory for public contract entrypoints that write
/// storage for an Address without authenticating that same Address.
pub fn scan(example_dir: &Path) -> Vec<Finding> {
    let mut findings = Vec::new();
    visit_rs_files(example_dir, example_dir, &mut findings);
    findings.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan_source(source: &str) -> Vec<Finding> {
        let file = syn::parse_file(source).unwrap();
        let helpers = collect_helper_writes(&file);
        let mut findings = Vec::new();
        for item in &file.items {
            if let Item::Impl(i) = item {
                if i.attrs.iter().any(|a| a.path().is_ident("contractimpl")) {
                    inspect_impl(i, source, "lib.rs", &helpers, &mut findings);
                }
            }
        }
        findings
    }

    #[test]
    fn flags_state_write_without_auth() {
        let source = r#"
            #[contractimpl]
            impl Contract {
                pub fn update(env: Env, player: Address) {
                    env.storage().persistent().set(&player, &1);
                }
            }
        "#;
        assert_eq!(scan_source(source).len(), 1);
    }

    #[test]
    fn accepts_authenticated_state_write() {
        let source = r#"
            #[contractimpl]
            impl Contract {
                pub fn update(env: Env, player: Address) {
                    player.require_auth();
                    env.storage().persistent().set(&player, &1);
                }
            }
        "#;
        assert!(scan_source(source).is_empty());
    }

    #[test]
    fn accepts_reasoned_allow_comment() {
        let source = r#"
            #[contractimpl]
            impl Contract {
                // cougr:allow-unauthenticated-state-write -- permissionless crank
                pub fn crank(env: Env, player: Address) {
                    env.storage().persistent().set(&player, &1);
                }
            }
        "#;
        assert!(scan_source(source).is_empty());
    }

    #[test]
    fn allow_comment_without_reason_does_not_suppress_finding() {
        let source = r#"
            #[contractimpl]
            impl Contract {
                // cougr:allow-unauthenticated-state-write
                pub fn crank(env: Env, player: Address) {
                    env.storage().persistent().set(&player, &1);
                }
            }
        "#;
        assert_eq!(scan_source(source).len(), 1);
    }

    #[test]
    fn authentication_of_another_address_does_not_count() {
        let source = r#"
            #[contractimpl]
            impl Contract {
                pub fn update(env: Env, player: Address, admin: Address) {
                    admin.require_auth();
                    env.storage().persistent().set(&player, &1);
                }
            }
        "#;
        assert_eq!(scan_source(source).len(), 1);
    }

    #[test]
    fn flags_constant_storage_key_write() {
        let source = r#"
            #[contractimpl]
            impl Contract {
                pub fn update(env: Env, player: Address) {
                    env.storage().instance().set(&ECS_WORLD_KEY, &player);
                }
            }
        "#;
        assert_eq!(scan_source(source).len(), 1);
    }

    #[test]
    fn accepts_require_auth_for_args() {
        let source = r#"
            #[contractimpl]
            impl Contract {
                pub fn update(env: Env, player: Address) {
                    player.require_auth_for_args((&env,));
                    env.storage().persistent().set(&player, &1);
                }
            }
        "#;
        assert!(scan_source(source).is_empty());
    }

    #[test]
    fn detects_generated_save_world_without_auth() {
        let source = r#"
            impl_soroban_game!(Contract, "world");

            #[contractimpl]
            impl Contract {
                pub fn update(env: Env, player: Address) {
                    let world = World::new();
                    Self::save_world(&env, &world);
                }
            }
        "#;

        assert_eq!(scan_source(source).len(), 1);
    }

    #[test]
    fn detects_storage_helper_call() {
        let source = r#"
            fn save(env: &Env, player: &Address) {
                env.storage().persistent().set(player, &1);
            }
            #[contractimpl]
            impl Contract {
                pub fn update(env: Env, player: Address) {
                    save(&env, &player);
                }
            }
        "#;
        assert_eq!(scan_source(source).len(), 1);
    }
}
