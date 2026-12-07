//! Implementation of the `veyrheim::discover_modules!(...)` function-like macro.
//!
//! Scans `src/` (or a specified subdirectory relative to `CARGO_MANIFEST_DIR`) at compile time and
//! emits sorted `pub mod <name>;` declarations for every Rust source file and module directory,
//! removing the need to maintain a manual `pub mod` list in `src/lib.rs`.

use std::collections::HashSet;
use std::path::PathBuf;

use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Ident, LitStr, Token, Visibility, bracketed, parse_quote};

struct DiscoverModulesArgs {
    vis: Visibility,
    dir: Option<String>,
    exclude: HashSet<String>,
}

impl Parse for DiscoverModulesArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut vis: Option<Visibility> = None;
        let mut dir: Option<String> = None;
        let mut exclude = HashSet::new();

        while !input.is_empty() {
            if input.peek(Token![pub]) {
                vis = Some(input.parse()?);
            } else if input.peek(LitStr) {
                let lit: LitStr = input.parse()?;
                dir = Some(lit.value());
            } else {
                let key: Ident = input.parse()?;
                match key.to_string().as_str() {
                    "dir" => {
                        let _eq: Token![=] = input.parse()?;
                        let lit: LitStr = input.parse()?;
                        dir = Some(lit.value());
                    }
                    "exclude" => {
                        let _eq: Token![=] = input.parse()?;
                        let content;
                        bracketed!(content in input);
                        let items = Punctuated::<LitStr, Token![,]>::parse_terminated(&content)?;
                        exclude.extend(items.into_iter().map(|s| s.value()));
                    }
                    other => {
                        return Err(syn::Error::new(
                            key.span(),
                            format!(
                                "unknown `discover_modules!` option `{other}`; expected `dir = \"...\"` or `exclude = [...]`"
                            ),
                        ));
                    }
                }
            }

            if !input.is_empty() {
                let _comma: Token![,] = input.parse()?;
            }
        }

        Ok(Self {
            vis: vis.unwrap_or_else(|| parse_quote!(pub)),
            dir,
            exclude,
        })
    }
}

pub fn expand_discover_modules(tokens: TokenStream) -> syn::Result<TokenStream> {
    let args: DiscoverModulesArgs = syn::parse2(tokens)?;
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").map_err(|_| {
        syn::Error::new(
            Span::call_site(),
            "`discover_modules!` requires `CARGO_MANIFEST_DIR` to be set by Cargo",
        )
    })?;

    let rel_dir = args.dir.as_deref().unwrap_or("src");
    let scan_dir = PathBuf::from(&manifest_dir).join(rel_dir);
    let modules = collect_module_names(&scan_dir, &args.exclude).map_err(|err| {
        syn::Error::new(
            Span::call_site(),
            format!(
                "`discover_modules!` failed to read `{}`: {err}",
                scan_dir.display()
            ),
        )
    })?;

    let vis = &args.vis;
    let decls: Vec<TokenStream> = modules
        .into_iter()
        .map(|name| {
            let ident = Ident::new(&name, Span::call_site());
            quote!(#vis mod #ident;)
        })
        .collect();

    Ok(quote!(#(#decls)*))
}

fn collect_module_names(
    dir: &std::path::Path,
    exclude: &HashSet<String>,
) -> std::io::Result<Vec<String>> {
    let mut names = Vec::new();
    let mut seen = HashSet::new();

    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let os_name = entry.file_name();
        let Some(name_str) = os_name.to_str() else {
            continue;
        };

        if name_str.starts_with('.') || name_str.starts_with('_') {
            continue;
        }

        let candidate = if file_type.is_file() {
            let Some(stem) = name_str.strip_suffix(".rs") else {
                continue;
            };
            if matches!(stem, "lib" | "main" | "mod" | "build") {
                continue;
            }
            stem.to_owned()
        } else if file_type.is_dir() {
            if name_str == "bin" || !entry.path().join("mod.rs").is_file() {
                continue;
            }
            name_str.to_owned()
        } else {
            continue;
        };

        if exclude.contains(&candidate) || !is_valid_module_ident(&candidate) {
            continue;
        }

        if seen.insert(candidate.clone()) {
            names.push(candidate);
        }
    }

    names.sort();
    Ok(names)
}

fn is_valid_module_ident(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_') && syn::parse_str::<Ident>(name).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_discover_modules_args_and_validates_idents() {
        let args: DiscoverModulesArgs =
            syn::parse2(quote!(pub(crate), dir = "src/domain", exclude = ["legacy", "old"]))
                .expect("parse args");
        assert_eq!(args.dir.as_deref(), Some("src/domain"));
        assert!(args.exclude.contains("legacy"));
        assert!(args.exclude.contains("old"));
        assert!(is_valid_module_ident("product_variant"));
        assert!(!is_valid_module_ident("123bad"));
        assert!(!is_valid_module_ident("my-file"));
    }

    #[test]
    fn collects_files_and_mod_directories_sorted() {
        let tmp =
            std::env::temp_dir().join(format!("veyrheim_discover_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("product")).unwrap();
        std::fs::create_dir_all(tmp.join("empty_dir")).unwrap();
        std::fs::create_dir_all(tmp.join("bin")).unwrap();
        std::fs::write(tmp.join("lib.rs"), "").unwrap();
        std::fs::write(tmp.join("main.rs"), "").unwrap();
        std::fs::write(tmp.join("audit_hook.rs"), "").unwrap();
        std::fs::write(tmp.join("ignored.rs"), "").unwrap();
        std::fs::write(tmp.join("product/mod.rs"), "").unwrap();
        std::fs::write(tmp.join("bin/tool.rs"), "").unwrap();

        let mut exclude = HashSet::new();
        exclude.insert("ignored".to_owned());
        let found = collect_module_names(&tmp, &exclude).expect("collect");
        assert_eq!(found, vec!["audit_hook", "product"]);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
