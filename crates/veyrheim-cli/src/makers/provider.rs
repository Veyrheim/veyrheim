//! Generator for `veyrheim make:provider`.

use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::makers::{MakerOutput, format_maker_summary};
use crate::naming::{is_valid_rust_ident, to_pascal_case, to_snake_case};
use crate::prompt::Prompter;
use crate::scaffold_resource::{GeneratedFile, write_generated_files};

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

/// Resolves [`MakeProviderOptions`] interactively when flags are omitted.
///
/// # Errors
///
/// Returns an error if required values are missing or invalid.
#[allow(clippy::too_many_arguments)]
pub fn resolve_provider_interactive(
    prompter: &mut dyn Prompter,
    resource: Option<String>,
    kind: Option<String>,
    name: Option<String>,
    uri_var: Option<String>,
    dir: PathBuf,
    state_field: Option<String>,
    state_type: Option<String>,
    force: bool,
) -> Result<MakeProviderOptions> {
    let resolved_resource = match resource {
        Some(r) => r,
        None => prompter.text("Target resource name (PascalCase, e.g. Book)", None)?,
    };
    let resolved_kind = match kind {
        Some(raw) => ProviderKind::parse(&raw)?,
        None if prompter.is_interactive() => {
            let idx =
                prompter.select("Provider kind", &["item", "collection", "subresource"], 0)?;
            match idx {
                1 => ProviderKind::Collection,
                2 => ProviderKind::Subresource,
                _ => ProviderKind::Item,
            }
        }
        None => ProviderKind::Item,
    };
    Ok(MakeProviderOptions {
        resource: resolved_resource,
        kind: resolved_kind,
        name,
        uri_var,
        dir,
        state_field: state_field.unwrap_or_else(|| "db".to_owned()),
        state_type: state_type.unwrap_or_else(|| "DatabaseConnection".to_owned()),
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

/// Writes the generated provider file to `opts.dir`.
///
/// # Errors
///
/// Returns an error if validation or writing fails.
pub fn create_provider(opts: &MakeProviderOptions) -> Result<MakerOutput> {
    let files = generate_provider_files(opts)?;
    let written = write_generated_files(&opts.dir, &files, opts.force)?;
    let res_snake = to_snake_case(&to_pascal_case(&opts.resource));
    let mut output = MakerOutput {
        written,
        wire_report: None,
        summary: String::new(),
    };
    output.summary = format_maker_summary(
        &output,
        &[format!(
            "Export the provider in `src/{res_snake}/provider/mod.rs` and bind it in `#[api(operations(...))]`."
        )],
    );
    Ok(output)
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
}
