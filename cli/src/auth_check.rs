//! Heuristic checks for public contract entrypoints that write state without
//! authorizing the address used by the write.

use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use syn::spanned::Spanned;
use syn::visit::Visit;
use syn::{Expr, ExprCall, ExprMethodCall, FnArg, ImplItem, ImplItemFn, Item, Pat, Type};

const ALLOW_MARKER: &str = "cougr:allow-unauthenticated:";

/// A state-writing public contract entrypoint with no matching address auth.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Finding {
    pub file: String,
    pub function: String,
    pub line: usize,
}

/// Find unauthenticated state writes in an example's `src/` Rust files.
pub fn scan_example(example_dir: &Path) -> Result<Vec<Finding>> {
    let source_dir = example_dir.join("src");
    if !source_dir.is_dir() {
        return Ok(Vec::new());
    }

    let mut files = Vec::new();
    collect_rust_files(&source_dir, &mut files)?;
    files.sort();

    let mut findings = Vec::new();
    for path in files {
        let source = fs::read_to_string(&path)
            .with_context(|| format!("cannot read Rust source {}", path.display()))?;
        let syntax = syn::parse_file(&source)
            .with_context(|| format!("cannot parse Rust source {}", path.display()))?;
        let relative = path
            .strip_prefix(example_dir)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        findings.extend(scan_file(&syntax, &source, &relative));
    }
    Ok(findings)
}

fn collect_rust_files(dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let path = entry.path();
        if file_type.is_dir() {
            collect_rust_files(&path, files)?;
        } else if file_type.is_file() && path.extension().is_some_and(|ext| ext == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

fn scan_file(file: &syn::File, source: &str, relative_path: &str) -> Vec<Finding> {
    let mut findings = Vec::new();
    for item in &file.items {
        let Item::Impl(item_impl) = item else {
            continue;
        };
        if !item_impl
            .attrs
            .iter()
            .any(|attr| attr.path().is_ident("contractimpl"))
        {
            continue;
        }

        let mut methods = BTreeMap::new();
        for impl_item in &item_impl.items {
            let ImplItem::Fn(function) = impl_item else {
                continue;
            };
            let address_params = address_parameter_names(&function.sig.inputs);
            let mut scan = FunctionScan::new(address_params.clone());
            scan.visit_block(&function.block);
            methods.insert(
                function.sig.ident.to_string(),
                MethodAnalysis {
                    function,
                    address_params,
                    scan,
                },
            );
        }

        // Follow calls between methods in the same contract impl so wrappers
        // such as reset_level are recognized when they delegate the write.
        let mut writing_methods: BTreeSet<String> = methods
            .iter()
            .filter(|(_, method)| method.scan.writes_state)
            .map(|(name, _)| name.clone())
            .collect();
        loop {
            let newly_writing: Vec<String> = methods
                .iter()
                .filter(|(name, method)| {
                    !writing_methods.contains(*name)
                        && method
                            .scan
                            .called_functions
                            .iter()
                            .any(|called| writing_methods.contains(called))
                })
                .map(|(name, _)| name.clone())
                .collect();
            if newly_writing.is_empty() {
                break;
            }
            writing_methods.extend(newly_writing);
        }

        for (name, method) in methods {
            let function = method.function;
            if !matches!(function.vis, syn::Visibility::Public(_)) {
                continue;
            }
            if method.address_params.is_empty() || !writing_methods.contains(&name) {
                continue;
            }

            let authorized_targets: BTreeSet<_> = method
                .scan
                .authorized_targets
                .intersection(&method.address_params)
                .cloned()
                .collect();
            let has_matching_auth = if method.scan.write_targets.is_empty() {
                authorized_targets == method.address_params
            } else {
                method.scan.write_targets.is_subset(&authorized_targets)
            };
            if has_matching_auth {
                continue;
            }

            let line = function.sig.ident.span().start().line;
            let end_line = function.block.span().end().line;
            if has_allow_comment(source, line, end_line) {
                continue;
            }

            findings.push(Finding {
                file: relative_path.to_string(),
                function: function.sig.ident.to_string(),
                line,
            });
        }
    }
    findings
}

fn address_parameter_names(
    inputs: &syn::punctuated::Punctuated<FnArg, syn::token::Comma>,
) -> BTreeSet<String> {
    inputs
        .iter()
        .filter_map(|input| match input {
            FnArg::Typed(arg) if is_address_type(&arg.ty) => match arg.pat.as_ref() {
                Pat::Ident(ident) => Some(ident.ident.to_string()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn is_address_type(ty: &Type) -> bool {
    match ty {
        Type::Path(path) => path
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "Address"),
        Type::Reference(reference) => is_address_type(&reference.elem),
        Type::Paren(paren) => is_address_type(&paren.elem),
        Type::Group(group) => is_address_type(&group.elem),
        _ => false,
    }
}

fn has_allow_comment(source: &str, function_line: usize, end_line: usize) -> bool {
    let lines: Vec<_> = source.lines().collect();
    let start = function_line.saturating_sub(2);
    let end = end_line.min(lines.len());
    lines[start..end].iter().any(|line| {
        line.trim_start()
            .strip_prefix("//")
            .and_then(|comment| {
                comment
                    .find(ALLOW_MARKER)
                    .map(|offset| &comment[offset + ALLOW_MARKER.len()..])
            })
            .is_some_and(|reason| !reason.trim().is_empty())
    })
}

struct FunctionScan {
    address_params: BTreeSet<String>,
    writes_state: bool,
    write_targets: BTreeSet<String>,
    authorized_targets: BTreeSet<String>,
    called_functions: BTreeSet<String>,
}

struct MethodAnalysis<'a> {
    function: &'a ImplItemFn,
    address_params: BTreeSet<String>,
    scan: FunctionScan,
}

impl FunctionScan {
    fn new(address_params: BTreeSet<String>) -> Self {
        Self {
            address_params,
            writes_state: false,
            write_targets: BTreeSet::new(),
            authorized_targets: BTreeSet::new(),
            called_functions: BTreeSet::new(),
        }
    }

    fn record_targets(
        address_params: &BTreeSet<String>,
        expr: &Expr,
        targets: &mut BTreeSet<String>,
    ) {
        let mut refs = ParameterReferences::default();
        refs.visit_expr(expr);
        targets.extend(
            refs.names
                .into_iter()
                .filter(|name| address_params.contains(name)),
        );
    }
}

impl<'ast> Visit<'ast> for FunctionScan {
    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        let method = call.method.to_string();
        self.called_functions.insert(method.clone());
        if method == "require_auth" || method == "require_auth_for_args" {
            Self::record_targets(
                &self.address_params,
                &call.receiver,
                &mut self.authorized_targets,
            );
        }

        if is_storage_write_method(&method) && is_storage_receiver(&call.receiver) {
            self.writes_state = true;
            if let Some(key) = call.args.first() {
                Self::record_targets(&self.address_params, key, &mut self.write_targets);
            }
        } else if is_world_save_helper(&method) {
            self.writes_state = true;
            for arg in &call.args {
                Self::record_targets(&self.address_params, arg, &mut self.write_targets);
            }
        }

        syn::visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if let Some(name) = call_path_last(&call.func) {
            self.called_functions.insert(name.clone());
            if is_world_save_helper(&name) {
                self.writes_state = true;
                for arg in &call.args {
                    Self::record_targets(&self.address_params, arg, &mut self.write_targets);
                }
            }
        }
        syn::visit::visit_expr_call(self, call);
    }
}

fn call_path_last(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Path(path) => path
            .path
            .segments
            .last()
            .map(|segment| segment.ident.to_string()),
        Expr::Paren(paren) => call_path_last(&paren.expr),
        Expr::Group(group) => call_path_last(&group.expr),
        _ => None,
    }
}

fn is_storage_write_method(method: &str) -> bool {
    matches!(method, "set" | "remove" | "extend_ttl")
}

fn is_storage_receiver(expr: &Expr) -> bool {
    contains_method(expr, "storage")
        && ["instance", "persistent", "temporary"]
            .iter()
            .any(|method| contains_method(expr, method))
}

fn contains_method(expr: &Expr, expected: &str) -> bool {
    match expr {
        Expr::MethodCall(call) => {
            call.method == expected || contains_method(&call.receiver, expected)
        }
        Expr::Call(call) => contains_method(&call.func, expected),
        Expr::Paren(paren) => contains_method(&paren.expr, expected),
        Expr::Group(group) => contains_method(&group.expr, expected),
        Expr::Field(field) => contains_method(&field.base, expected),
        Expr::Reference(reference) => contains_method(&reference.expr, expected),
        _ => false,
    }
}

fn is_world_save_helper(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.ends_with("save_to_instance")
        || name.ends_with("save_to_storage")
        || ((name.contains("world") || name.contains("state") || name.contains("game"))
            && (name.contains("save")
                || name.contains("store")
                || name.contains("persist")
                || name.starts_with("storage_set")))
}

#[derive(Default)]
struct ParameterReferences {
    names: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for ParameterReferences {
    fn visit_expr_path(&mut self, path: &'ast syn::ExprPath) {
        if path.qself.is_none() && path.path.segments.len() == 1 {
            if let Some(segment) = path.path.segments.first() {
                self.names.insert(segment.ident.to_string());
            }
        }
        syn::visit::visit_expr_path(self, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(source: &str) -> Vec<Finding> {
        let file = syn::parse_file(source).expect("parse fixture");
        scan_file(&file, source, "src/lib.rs")
    }

    #[test]
    fn finds_address_state_write_through_storage_helper() {
        let findings = scan(
            r#"
            #[contractimpl]
            impl Game {
                pub fn jump(env: Env, player: Address) {
                    storage_set_world(&env, &player, &world);
                }
            }
            "#,
        );
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].function, "jump");
        assert_eq!(findings[0].line, 4);
    }

    #[test]
    fn recognizes_simple_world_save_helpers() {
        let findings = scan(
            r#"
            #[contractimpl]
            impl Game {
                pub fn update(env: Env, player: Address) {
                    world.save_to_instance(&env);
                }
            }
            "#,
        );
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].function, "update");
    }

    #[test]
    fn ignores_functions_without_a_storage_write() {
        let findings = scan(
            r#"
            #[contractimpl]
            impl Game {
                pub fn view(player: Address) -> u32 { player.to_string().len() }
            }
            "#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn allows_annotated_permissionless_state_write_with_reason() {
        let findings = scan(
            r#"
            #[contractimpl]
            impl Game {
                // cougr:allow-unauthenticated: anyone may advance the public tick
                pub fn crank(env: Env, player: Address) {
                    env.storage().persistent().set(&player, &1_u32);
                }
            }
            "#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn allow_comment_without_a_reason_does_not_suppress_a_finding() {
        let findings = scan(
            r#"
            #[contractimpl]
            impl Game {
                // cougr:allow-unauthenticated:
                pub fn crank(env: Env, player: Address) {
                    env.storage().persistent().set(&player, &1_u32);
                }
            }
            "#,
        );
        assert_eq!(findings.len(), 1);
    }

    #[test]
    fn allow_marker_in_a_string_is_not_a_comment_exemption() {
        let findings = scan(
            r#"
            #[contractimpl]
            impl Game {
                pub fn crank(env: Env, player: Address) {
                    let _note = "// cougr:allow-unauthenticated: public tick";
                    env.storage().persistent().set(&player, &1_u32);
                }
            }
            "#,
        );
        assert_eq!(findings.len(), 1);
    }

    #[test]
    fn auth_on_a_different_address_parameter_does_not_satisfy_the_check() {
        let findings = scan(
            r#"
            #[contractimpl]
            impl Game {
                pub fn update(env: Env, player: Address, admin: Address) {
                    admin.require_auth();
                    env.storage().persistent().set(&player, &1_u32);
                }
            }
            "#,
        );
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].function, "update");
    }

    #[test]
    fn auth_on_the_address_used_as_storage_key_is_accepted() {
        let findings = scan(
            r#"
            #[contractimpl]
            impl Game {
                pub fn update(env: Env, player: Address) {
                    player.require_auth_for_args();
                    env.storage().persistent().set(&player, &1_u32);
                }
            }
            "#,
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn follows_writes_delegated_to_another_contract_method() {
        let findings = scan(
            r#"
            #[contractimpl]
            impl Game {
                pub fn init_level(env: Env, player: Address) {
                    env.storage().instance().set(&KEY, &player);
                }

                pub fn reset_level(env: Env, player: Address) {
                    Self::init_level(env, player);
                }
            }
            "#,
        );
        assert_eq!(findings.len(), 2);
        assert!(findings
            .iter()
            .any(|finding| finding.function == "reset_level"));
    }
}
