//! Generator for `veyrheim make:provider`.

use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::naming::{is_valid_rust_ident, to_pascal_case, to_snake_case};
use crate::project_index::ProjectIndex;
use crate::prompt::{Prompter, SelectItem, TextPrompt};
use crate::scaffold_resource::GeneratedFile;

/// Kind of state provider to generate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProviderKind {
    /// Single-item `veyrheim::ItemProvider`.
    #[default]
    Item,
    /// Collection `veyrheim::CollectionProvider`.
    Collection,
    /// Subresource `veyrheim::CollectionProvider` with typed URI variables.
    Subresource,
}

impl ProviderKind {
    /// Parses a provider kind string (`item`, `collection`, or `subresource`).
    ///
    /// # Errors
    ///
    /// Returns an error if `raw` is not recognized.
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "item" => Ok(Self::Item),
            "collection" | "list" => Ok(Self::Collection),
            "subresource" | "sub" => Ok(Self::Subresource),
            other => bail!(
                "unknown provider kind `{other}`; expected `item`, `collection`, or `subresource`"
            ),
        }
    }
}

/// Options for `veyrheim make:provider`.
#[derive(Debug, Clone)]
pub struct MakeProviderOptions {
    /// Target resource name in `PascalCase` (e.g. `Book`).
    pub resource: String,
    /// Provider kind (`item`, `collection`, or `subresource`).
    pub kind: ProviderKind,
    /// Optional explicit provider struct name (defaults to `<Resource>ItemProvider` etc.).
    pub name: Option<String>,
    /// URI variable placeholder name for subresource providers (defaults to `parent_id`).
    pub uri_var: Option<String>,
    /// Parent source directory (defaults to `src`).
    pub dir: PathBuf,
    /// Injected state field name (defaults to `db`).
    pub state_field: String,
    /// Injected state Rust type (defaults to `DatabaseConnection`).
    pub state_type: String,
    /// Overwrite existing files if present.
    pub force: bool,
}

/// Project-aware interactive wizard for `veyrheim make:provider`.
///
/// Autocompletes existing resources from `index`, displays descriptive provider kind choices,
/// prompts `uri_var` for subresource providers, and infers smart state defaults from `index`.
///
/// # Errors
///
/// Returns an error if required values are missing or invalid.
#[allow(clippy::too_many_arguments)]
pub fn resolve_provider_wizard(
    prompter: &mut dyn Prompter,
    index: &ProjectIndex,
    resource: Option<String>,
    kind: Option<String>,
    name: Option<String>,
    uri_var: Option<String>,
    dir: PathBuf,
    state_field: Option<String>,
    state_type: Option<String>,
    force: bool,
) -> Result<MakeProviderOptions> {
    let suggestions = index.resource_names();
    let resolved_resource = if let Some(r) = resource {
        r
    } else {
        let validator = |raw: &str| {
            let pascal = to_pascal_case(raw.trim());
            if is_valid_rust_ident(&pascal) {
                Ok(())
            } else {
                Err(format!("`{raw}` is not a valid resource identifier"))
            }
        };
        prompter.text_with_options(
            TextPrompt::new("Target resource name (PascalCase, e.g. Book)")
                .placeholder("Book")
                .suggestions(&suggestions)
                .validator(&validator),
        )?
    };

    let resolved_kind = match kind {
        Some(raw) => ProviderKind::parse(&raw)?,
        None if prompter.is_interactive() => {
            let items = [
                SelectItem::new(
                    "item",
                    "Single-item `ItemProvider<T>` (GET/PUT/PATCH/DELETE)",
                ),
                SelectItem::new(
                    "collection",
                    "Paginated `CollectionProvider<T>` (GET collection)",
                ),
                SelectItem::new(
                    "subresource",
                    "Subresource `CollectionProvider<T, UriVars>` with parent URI variable",
                ),
            ];
            let idx = prompter.select_items("Provider kind", &items, 0)?;
            match idx {
                1 => ProviderKind::Collection,
                2 => ProviderKind::Subresource,
                _ => ProviderKind::Item,
            }
        }
        None => ProviderKind::Item,
    };

    let resolved_uri_var = match uri_var {
        Some(v) => Some(v),
        None if resolved_kind == ProviderKind::Subresource && prompter.is_interactive() => {
            let var = prompter.text_with_options(
                TextPrompt::new("Parent URI variable name (snake_case)")
                    .default("parent_id")
                    .placeholder("author_id"),
            )?;
            Some(var)
        }
        None => None,
    };

    let default_state_type = if index.has_orm {
        "DatabaseConnection".to_owned()
    } else if let Some(first_state) = index.state_types.first() {
        first_state.clone()
    } else {
        "DatabaseConnection".to_owned()
    };
    let default_state_field = if default_state_type == "DatabaseConnection" {
        "db".to_owned()
    } else {
        "store".to_owned()
    };

    Ok(MakeProviderOptions {
        resource: resolved_resource,
        kind: resolved_kind,
        name,
        uri_var: resolved_uri_var,
        dir,
        state_field: state_field.unwrap_or(default_state_field),
        state_type: state_type.unwrap_or(default_state_type),
        force,
    })
}

/// Renders the provider source file without touching disk.
///
/// # Errors
///
/// Returns an error if the resource or provider name is invalid.
pub fn generate_provider_files(opts: &MakeProviderOptions) -> Result<Vec<GeneratedFile>> {
    let res_pascal = to_pascal_case(&opts.resource);
    if !is_valid_rust_ident(&res_pascal) {
        bail!("invalid resource name `{}`", opts.resource);
    }
    let res_snake = to_snake_case(&res_pascal);

    let default_name = match opts.kind {
        ProviderKind::Item => format!("{res_pascal}ItemProvider"),
        ProviderKind::Collection => format!("{res_pascal}CollectionProvider"),
        ProviderKind::Subresource => format!("{res_pascal}SubresourceProvider"),
    };
    let provider_name = opts.name.as_deref().map_or(default_name, to_pascal_case);
    if !is_valid_rust_ident(&provider_name) {
        bail!("invalid provider name `{provider_name}`");
    }
    let file_stem = match opts.kind {
        ProviderKind::Item if opts.name.is_none() => "item".to_owned(),
        ProviderKind::Collection if opts.name.is_none() => "collection".to_owned(),
        ProviderKind::Subresource if opts.name.is_none() => "subresource".to_owned(),
        _ => to_snake_case(&provider_name),
    };

    let state_field = &opts.state_field;
    let state_type = &opts.state_type;
    let sea_orm_import = if state_type == "DatabaseConnection" {
        "use sea_orm::DatabaseConnection;\n"
    } else {
        ""
    };

    let contents = match opts.kind {
        ProviderKind::Item => format!(
            r#"//! Item state provider for [`{res_pascal}`].

{sea_orm_import}use veyrheim::{{ApiError, ItemContext, ItemProvider, provider}};

use crate::{res_snake}::{res_pascal};

/// Loads a single [`{res_pascal}`] by identifier.
#[provider({state_field}: {state_type})]
impl ItemProvider<{res_pascal}> for {provider_name} {{
    async fn provide(&self, ctx: &ItemContext<{res_pascal}>) -> Result<Option<{res_pascal}>, ApiError> {{
        let _id = ctx.id();
        let _state = &self.{state_field};
        todo!("load `{res_pascal}` by id")
    }}
}}
"#
        ),
        ProviderKind::Collection => format!(
            r"//! Collection state provider for [`{res_pascal}`].

{sea_orm_import}use veyrheim::{{ApiError, CollectionContext, CollectionProvider, Page, provider}};

use crate::{res_snake}::{res_pascal};

/// Loads a paginated collection of [`{res_pascal}`] items.
#[provider({state_field}: {state_type})]
impl CollectionProvider<{res_pascal}> for {provider_name} {{
    async fn provide(
        &self,
        ctx: &CollectionContext<{res_pascal}>,
    ) -> Result<Page<{res_pascal}>, ApiError> {{
        let _state = &self.{state_field};
        Ok(Page::numbered(
            Vec::new(),
            ctx.pagination().page(),
            ctx.pagination().items_per_page(),
            0,
        ))
    }}
}}
"
        ),
        ProviderKind::Subresource => render_subresource_provider(
            opts,
            &res_pascal,
            &res_snake,
            &provider_name,
            sea_orm_import,
            state_field,
            state_type,
        )?,
    };

    Ok(vec![GeneratedFile {
        relative_path: PathBuf::from(format!("{res_snake}/provider/{file_stem}.rs")),
        contents,
    }])
}

fn render_subresource_provider(
    opts: &MakeProviderOptions,
    res_pascal: &str,
    res_snake: &str,
    provider_name: &str,
    sea_orm_import: &str,
    state_field: &str,
    state_type: &str,
) -> Result<String> {
    let uri_var_name = opts
        .uri_var
        .as_deref()
        .map_or_else(|| "parent_id".to_owned(), to_snake_case);
    if !is_valid_rust_ident(&uri_var_name) {
        bail!("invalid URI variable identifier `{uri_var_name}`");
    }
    Ok(format!(
        r"//! Subresource collection provider for [`{res_pascal}`].

{sea_orm_import}use veyrheim::core::UriVariables;
use veyrheim::{{ApiError, CollectionContext, CollectionProvider, Page, provider}};

use crate::{res_snake}::{res_pascal};

/// Typed URI variables extracted for [`{provider_name}`].
#[derive(Debug, Clone)]
pub struct {provider_name}UriVars {{
    /// Parent resource identifier from the URI template.
    pub {uri_var_name}: String,
}}

impl UriVariables for {provider_name}UriVars {{
    fn parse_single_segment(raw: &str) -> Result<Self, ApiError> {{
        Ok(Self {{
            {uri_var_name}: raw.to_owned(),
        }})
    }}
}}

/// Loads a paginated subresource collection of [`{res_pascal}`] items.
#[provider({state_field}: {state_type})]
impl CollectionProvider<{res_pascal}, {provider_name}UriVars> for {provider_name} {{
    async fn provide(
        &self,
        ctx: &CollectionContext<{res_pascal}, {provider_name}UriVars>,
    ) -> Result<Page<{res_pascal}>, ApiError> {{
        let _parent_id = &ctx.uri_variables().{uri_var_name};
        let _state = &self.{state_field};
        Ok(Page::numbered(
            Vec::new(),
            ctx.pagination().page(),
            ctx.pagination().items_per_page(),
            0,
        ))
    }}
}}
"
    ))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn generates_item_collection_and_subresource_providers() {
        let item = generate_provider_files(&MakeProviderOptions {
            resource: "Book".to_owned(),
            kind: ProviderKind::Item,
            name: None,
            uri_var: None,
            dir: PathBuf::from("src"),
            state_field: "db".to_owned(),
            state_type: "DatabaseConnection".to_owned(),
            force: false,
        })
        .unwrap();
        assert_eq!(item[0].relative_path, Path::new("book/provider/item.rs"));
        assert!(
            item[0]
                .contents
                .contains("impl ItemProvider<Book> for BookItemProvider")
        );

        let sub = generate_provider_files(&MakeProviderOptions {
            resource: "Book".to_owned(),
            kind: ProviderKind::Subresource,
            name: Some("AuthorBooksProvider".to_owned()),
            uri_var: Some("author_id".to_owned()),
            dir: PathBuf::from("src"),
            state_field: "db".to_owned(),
            state_type: "DatabaseConnection".to_owned(),
            force: false,
        })
        .unwrap();
        assert!(sub[0].contents.contains(
            "impl CollectionProvider<Book, AuthorBooksProviderUriVars> for AuthorBooksProvider"
        ));
        assert!(
            sub[0]
                .contents
                .contains("impl UriVariables for AuthorBooksProviderUriVars")
        );
        assert!(sub[0].contents.contains("pub author_id: String"));
    }

    #[test]
    fn provider_parses_kinds_generates_collection_and_rejects_invalid_inputs() {
        assert_eq!(ProviderKind::parse("item").unwrap(), ProviderKind::Item);
        assert_eq!(
            ProviderKind::parse("list").unwrap(),
            ProviderKind::Collection
        );
        assert_eq!(
            ProviderKind::parse("sub").unwrap(),
            ProviderKind::Subresource
        );
        assert!(ProviderKind::parse("invalid").is_err());

        let coll = generate_provider_files(&MakeProviderOptions {
            resource: "Book".to_owned(),
            kind: ProviderKind::Collection,
            name: None,
            uri_var: None,
            dir: PathBuf::from("src"),
            state_field: "store".to_owned(),
            state_type: "BookStore".to_owned(),
            force: false,
        })
        .unwrap();
        assert_eq!(
            coll[0].relative_path,
            Path::new("book/provider/collection.rs")
        );
        assert!(coll[0].contents.contains("impl CollectionProvider<Book>"));
        assert!(
            !coll[0]
                .contents
                .contains("use sea_orm::DatabaseConnection;")
        );

        assert!(
            generate_provider_files(&MakeProviderOptions {
                resource: "123Bad".to_owned(),
                kind: ProviderKind::Item,
                name: None,
                uri_var: None,
                dir: PathBuf::from("src"),
                state_field: "db".to_owned(),
                state_type: "DatabaseConnection".to_owned(),
                force: false,
            })
            .is_err()
        );
        assert!(
            generate_provider_files(&MakeProviderOptions {
                resource: "Book".to_owned(),
                kind: ProviderKind::Item,
                name: Some("99Bad".to_owned()),
                uri_var: None,
                dir: PathBuf::from("src"),
                state_field: "db".to_owned(),
                state_type: "DatabaseConnection".to_owned(),
                force: false,
            })
            .is_err()
        );

        let mut prompter = crate::prompt::NonInteractivePrompter;
        let index = ProjectIndex::default();
        assert!(
            resolve_provider_wizard(
                &mut prompter,
                &index,
                None,
                None,
                None,
                None,
                PathBuf::from("src"),
                None,
                None,
                false,
            )
            .is_err()
        );
    }
}
