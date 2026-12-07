//! Fast, zero-compile static project index powered by `syn` AST and filesystem scanning.
//!
//! Used by interactive makers and dynamic shell completions to offer context-aware suggestions
//! for resources, entities, routes, state types, security attributes, and migrations without
//! invoking `cargo build`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use syn::{Attribute, Expr, Fields, Item, ItemEnum, ItemStruct, Type};

use crate::naming::to_pascal_case;
use crate::project::ProjectContext;

/// A field on an [`IndexedResource`] or column on an [`IndexedEntity`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedField {
    /// Rust field identifier.
    pub name: String,
    /// Compact Rust type string (for example `Uuid`, `String`, `Option<String>`).
    pub rust_type: String,
    /// `true` if annotated with `#[api(identifier)]` or `#[sea_orm(primary_key...)]`.
    pub is_identifier: bool,
    /// `true` if the Rust type is `Option<...>`.
    pub is_nullable: bool,
}

/// Statically discovered `#[derive(ApiResource)]` struct and its sibling module structure.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct IndexedResource {
    /// API resource short name (from `#[api(short_name = "...")]` or struct identifier).
    pub short_name: String,
    /// Rust struct identifier.
    pub struct_name: String,
    /// Resource module name (for example `book` for `src/book/mod.rs`).
    pub module_name: String,
    /// Source file where the resource struct is defined.
    pub file_path: PathBuf,
    /// Base URI path (for example `/api/books`).
    pub base_path: String,
    /// Rust identifier type (from the `#[api(identifier)]` field, defaulting to `"Uuid"`).
    pub id_type: String,
    /// Named fields declared on the resource struct.
    pub fields: Vec<IndexedField>,
    /// Operation kinds declared inside `#[api(operations(...))]`.
    pub operations: Vec<String>,
    /// `true` when a sibling `entity/` directory or `entity.rs` file exists.
    pub has_entity: bool,
    /// `true` when a sibling `mapper/` directory or `mapper.rs` file exists.
    pub has_mapper: bool,
    /// `true` when a sibling `provider/` directory exists.
    pub has_provider_dir: bool,
    /// `true` when a sibling `processor/` directory exists.
    pub has_processor_dir: bool,
}

/// Statically discovered `SeaORM` `#[derive(DeriveEntityModel)]` entity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedEntity {
    /// Logical entity name (typically `PascalCase` of the owning module or table).
    pub name: String,
    /// Database table name from `#[sea_orm(table_name = "...")]`.
    pub table_name: String,
    /// Source file where the entity `Model` struct is defined.
    pub file_path: PathBuf,
    /// Named columns on the entity `Model` struct.
    pub columns: Vec<IndexedField>,
    /// Variant names from a sibling `enum Relation` in the same file.
    pub relations: Vec<String>,
}

/// Fast static index of a Veyrheim project's resources, entities, routes, states, security
/// attributes, and migrations.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ProjectIndex {
    /// Project root directory, if discovered.
    pub project_root: Option<PathBuf>,
    /// Cargo `[package].name`, if discovered.
    pub package_name: Option<String>,
    /// Whether ORM support is detected in the project.
    pub has_orm: bool,
    /// Inferred relational database backend (`sqlite`, `postgres`, or `mysql`), if detectable.
    pub db_backend: Option<crate::db::DbBackendKind>,
    /// Discovered `ApiResource` definitions.
    pub resources: Vec<IndexedResource>,
    /// Discovered `SeaORM` entity definitions.
    pub entities: Vec<IndexedEntity>,
    /// Inferred route URI templates from discovered resources.
    pub route_paths: Vec<String>,
    /// Discovered shared state struct names (e.g. `*Store`, `DatabaseConnection`).
    pub state_types: Vec<String>,
    /// Discovered `is_granted('...')` role/attribute names plus common defaults.
    pub security_attributes: Vec<String>,
    /// Migration filenames under `migrations/`.
    pub migrations: Vec<String>,
}

impl ProjectIndex {
    /// Scans a `src/` directory statically without requiring a `Cargo.toml`.
    pub fn scan_dir(src_dir: &Path) -> Self {
        let project_root = src_dir.parent().map(Path::to_path_buf);
        let migrations_dir = project_root.as_deref().map(|root| root.join("migrations"));
        scan_sources(
            project_root,
            None,
            false,
            None,
            src_dir,
            migrations_dir.as_deref(),
        )
    }

    /// Scans a discovered [`ProjectContext`] statically.
    pub fn from_project(project: &ProjectContext) -> Self {
        scan_sources(
            Some(project.root.clone()),
            project.package_name.clone(),
            project.has_orm,
            project.db_backend,
            &project.src_dir,
            Some(&project.migrations_dir),
        )
    }

    /// Best-effort static scan from the current working directory.
    ///
    /// Returns an empty index (with default security attributes) if no Cargo project is found.
    pub fn discover_cwd() -> Self {
        match ProjectContext::discover(None, None) {
            Ok(project) => Self::from_project(&project),
            Err(_) => Self {
                security_attributes: vec!["ROLE_ADMIN".to_owned(), "ROLE_USER".to_owned()],
                ..Self::default()
            },
        }
    }

    /// Returns all indexed resource short names in order.
    pub fn resource_names(&self) -> Vec<String> {
        self.resources
            .iter()
            .map(|r| r.short_name.clone())
            .collect()
    }

    /// Returns all indexed entity names in order.
    pub fn entity_names(&self) -> Vec<String> {
        self.entities.iter().map(|e| e.name.clone()).collect()
    }

    /// Returns all indexed entity table names in order.
    pub fn table_names(&self) -> Vec<String> {
        self.entities.iter().map(|e| e.table_name.clone()).collect()
    }

    /// Finds a resource by short name, struct name, or module name (case-insensitive).
    pub fn find_resource(&self, name: &str) -> Option<&IndexedResource> {
        self.resources.iter().find(|r| {
            r.short_name.eq_ignore_ascii_case(name)
                || r.struct_name.eq_ignore_ascii_case(name)
                || r.module_name.eq_ignore_ascii_case(name)
        })
    }

    /// Finds an entity by logical name or table name (case-insensitive).
    pub fn find_entity(&self, name: &str) -> Option<&IndexedEntity> {
        self.entities
            .iter()
            .find(|e| e.name.eq_ignore_ascii_case(name) || e.table_name.eq_ignore_ascii_case(name))
    }
}

fn scan_sources(
    project_root: Option<PathBuf>,
    package_name: Option<String>,
    initial_has_orm: bool,
    db_backend: Option<crate::db::DbBackendKind>,
    src_dir: &Path,
    migrations_dir: Option<&Path>,
) -> ProjectIndex {
    let mut rust_files = Vec::new();
    if src_dir.is_dir() {
        crate::project::collect_rust_files(src_dir, &mut rust_files);
    }
    rust_files.sort();

    let mut resources = Vec::new();
    let mut entities = Vec::new();
    let mut route_set = BTreeSet::new();
    let mut state_set = BTreeSet::new();
    let mut security_set = BTreeSet::from(["ROLE_ADMIN".to_owned(), "ROLE_USER".to_owned()]);
    let mut has_orm = initial_has_orm;

    for path in &rust_files {
        let Ok(source) = fs::read_to_string(path) else {
            continue;
        };

        extract_is_granted_attributes(&source, &mut security_set);

        let Ok(file) = syn::parse_file(&source) else {
            continue;
        };

        let relations_in_file = extract_relation_variants(&file.items);

        for item in &file.items {
            let Item::Struct(item_struct) = item else {
                continue;
            };

            if is_api_resource(&item_struct.attrs) {
                let (res, routes) = parse_indexed_resource(item_struct, path);
                for route in routes {
                    route_set.insert(route);
                }
                resources.push(res);
            }

            if has_derive(&item_struct.attrs, "DeriveEntityModel") {
                has_orm = true;
                entities.push(parse_indexed_entity(item_struct, path, &relations_in_file));
            }

            let ident_str = item_struct.ident.to_string();
            if is_candidate_state_type(&ident_str) {
                state_set.insert(ident_str);
            }
        }
    }

    if has_orm {
        state_set.insert("DatabaseConnection".to_owned());
    }

    resources.sort_by(|a, b| a.short_name.cmp(&b.short_name));
    entities.sort_by(|a, b| a.name.cmp(&b.name));

    let migrations = migrations_dir.map_or_else(Vec::new, collect_migrations);

    ProjectIndex {
        project_root,
        package_name,
        has_orm,
        db_backend,
        resources,
        entities,
        route_paths: route_set.into_iter().collect(),
        state_types: state_set.into_iter().collect(),
        security_attributes: security_set.into_iter().collect(),
        migrations,
    }
}

fn collect_migrations(dir: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return names;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if matches!(file_name, "mod.rs" | "lib.rs" | "main.rs") {
            continue;
        }
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("sql") || ext.eq_ignore_ascii_case("rs"))
        {
            names.push(file_name.to_owned());
        }
    }
    names.sort();
    names
}

pub(crate) fn is_api_resource(attrs: &[Attribute]) -> bool {
    has_derive(attrs, "ApiResource") || has_attr_ident(attrs, "api_resource")
}

pub(crate) fn has_attr_ident(attrs: &[Attribute], target: &str) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|seg| seg.ident == target)
    })
}

pub(crate) fn has_derive(attrs: &[Attribute], target: &str) -> bool {
    for attr in attrs {
        if !attr.path().is_ident("derive") {
            continue;
        }
        let mut found = false;
        let _ = attr.parse_nested_meta(|meta| {
            if meta
                .path
                .segments
                .last()
                .is_some_and(|seg| seg.ident == target)
            {
                found = true;
            }
            Ok(())
        });
        if found {
            return true;
        }
    }
    false
}

fn parse_indexed_resource(item: &ItemStruct, file_path: &Path) -> (IndexedResource, Vec<String>) {
    let struct_name = item.ident.to_string();
    let mut short_name = struct_name.clone();
    let mut base_path = format!("/api/{}s", struct_name.to_ascii_lowercase());
    let mut operations = Vec::new();
    let mut routes = Vec::new();

    for attr in &item.attrs {
        let is_resource_attr = attr.path().is_ident("api")
            || attr
                .path()
                .segments
                .last()
                .is_some_and(|seg| seg.ident == "api_resource");
        if !is_resource_attr {
            continue;
        }
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("short_name") {
                if let Some(s) = parse_lit_str(&meta) {
                    short_name = s;
                }
            } else if meta.path.is_ident("path") {
                if let Some(s) = parse_lit_str(&meta) {
                    base_path = s;
                }
            } else if meta.path.is_ident("operations") {
                let _ = meta.parse_nested_meta(|op_meta| {
                    if let Some(kind_ident) = op_meta.path.get_ident() {
                        let kind = kind_ident.to_string();
                        let mut explicit_path = None;
                        let _ = op_meta.parse_nested_meta(|inner| {
                            if inner.path.is_ident("path") {
                                explicit_path = parse_lit_str(&inner);
                            } else {
                                consume_unknown_meta(&inner);
                            }
                            Ok(())
                        });

                        let route = explicit_path.unwrap_or_else(|| match kind.as_str() {
                            "get" | "put" | "patch" | "delete" => format!("{base_path}/{{id}}"),
                            _ => base_path.clone(),
                        });
                        routes.push(route);
                        operations.push(kind);
                    } else {
                        consume_unknown_meta(&op_meta);
                    }
                    Ok(())
                });
            } else {
                consume_unknown_meta(&meta);
            }
            Ok(())
        });
    }

    let (fields, id_type) = parse_resource_fields(&item.fields);

    let module_name = infer_module_name(file_path, &struct_name);
    let sibling_dir = file_path.parent().unwrap_or_else(|| Path::new("."));
    let has_entity = sibling_dir.join("entity").is_dir() || sibling_dir.join("entity.rs").is_file();
    let has_mapper = sibling_dir.join("mapper").is_dir() || sibling_dir.join("mapper.rs").is_file();
    let has_provider_dir = sibling_dir.join("provider").is_dir();
    let has_processor_dir = sibling_dir.join("processor").is_dir();

    let resource = IndexedResource {
        short_name,
        struct_name,
        module_name,
        file_path: file_path.to_path_buf(),
        base_path,
        id_type: id_type.unwrap_or_else(|| "Uuid".to_owned()),
        fields,
        operations,
        has_entity,
        has_mapper,
        has_provider_dir,
        has_processor_dir,
    };

    (resource, routes)
}

fn parse_resource_fields(fields: &Fields) -> (Vec<IndexedField>, Option<String>) {
    let mut parsed = Vec::new();
    let mut id_type = None;

    if let Fields::Named(named) = fields {
        for field in &named.named {
            let Some(ident) = &field.ident else {
                continue;
            };
            let rust_type = type_to_compact_string(&field.ty);
            let is_nullable = rust_type.starts_with("Option<");
            let mut is_identifier = false;

            for attr in &field.attrs {
                if !attr.path().is_ident("api") {
                    continue;
                }
                let _ = attr.parse_nested_meta(|meta| {
                    if meta.path.is_ident("identifier") {
                        is_identifier = true;
                    } else {
                        consume_unknown_meta(&meta);
                    }
                    Ok(())
                });
            }

            if is_identifier {
                id_type = Some(rust_type.clone());
            }

            parsed.push(IndexedField {
                name: ident.to_string(),
                rust_type,
                is_identifier,
                is_nullable,
            });
        }
    }

    if id_type.is_none()
        && let Some(id_field) = parsed.iter_mut().find(|f| f.name == "id")
    {
        id_field.is_identifier = true;
        id_type = Some(id_field.rust_type.clone());
    }

    (parsed, id_type)
}

fn parse_indexed_entity(
    item: &ItemStruct,
    file_path: &Path,
    relations: &[String],
) -> IndexedEntity {
    let mut table_name = None;
    for attr in &item.attrs {
        if !attr.path().is_ident("sea_orm") {
            continue;
        }
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("table_name") {
                table_name = parse_lit_str(&meta);
            } else {
                consume_unknown_meta(&meta);
            }
            Ok(())
        });
    }

    let mut columns = Vec::new();
    if let Fields::Named(named) = &item.fields {
        for field in &named.named {
            let Some(ident) = &field.ident else {
                continue;
            };
            let rust_type = type_to_compact_string(&field.ty);
            let is_nullable = rust_type.starts_with("Option<");
            let mut is_identifier = false;

            for attr in &field.attrs {
                if !attr.path().is_ident("sea_orm") {
                    continue;
                }
                let _ = attr.parse_nested_meta(|meta| {
                    if meta.path.is_ident("primary_key") {
                        is_identifier = true;
                    } else {
                        consume_unknown_meta(&meta);
                    }
                    Ok(())
                });
            }

            columns.push(IndexedField {
                name: ident.to_string(),
                rust_type,
                is_identifier,
                is_nullable,
            });
        }
    }

    let inferred_name = infer_entity_name(file_path, table_name.as_deref());
    let resolved_table = table_name.unwrap_or_else(|| inferred_name.to_ascii_lowercase());

    IndexedEntity {
        name: inferred_name,
        table_name: resolved_table,
        file_path: file_path.to_path_buf(),
        columns,
        relations: relations.to_vec(),
    }
}

pub(crate) fn extract_relation_variants(items: &[Item]) -> Vec<String> {
    for item in items {
        if let Item::Enum(ItemEnum {
            ident, variants, ..
        }) = item
            && ident == "Relation"
        {
            return variants.iter().map(|v| v.ident.to_string()).collect();
        }
    }
    Vec::new()
}

fn infer_module_name(file_path: &Path, fallback_struct: &str) -> String {
    let stem = file_path.file_stem().and_then(|s| s.to_str());
    if stem == Some("mod")
        && let Some(parent_name) = file_path
            .parent()
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
    {
        return parent_name.to_owned();
    }
    stem.map_or_else(|| fallback_struct.to_ascii_lowercase(), ToOwned::to_owned)
}

fn infer_entity_name(file_path: &Path, table_name: Option<&str>) -> String {
    let stem = file_path.file_stem().and_then(|s| s.to_str());
    let parent = file_path.parent();
    let parent_name = parent.and_then(Path::file_name).and_then(|s| s.to_str());

    if stem == Some("mod") && parent_name == Some("entity") {
        if let Some(grandparent) = parent
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
        {
            return to_pascal_case(grandparent);
        }
    } else if stem == Some("entity") {
        if let Some(p) = parent_name {
            return to_pascal_case(p);
        }
    } else if let Some(s) = stem
        && s != "mod"
        && s != "lib"
        && s != "main"
    {
        return to_pascal_case(s);
    }

    table_name.map_or_else(|| "Entity".to_owned(), to_pascal_case)
}

fn is_candidate_state_type(ident: &str) -> bool {
    ident.ends_with("Store")
        || ident.ends_with("Pool")
        || ident.ends_with("State")
        || ident.ends_with("Client")
        || ident.ends_with("Repository")
}

fn extract_is_granted_attributes(source: &str, out: &mut BTreeSet<String>) {
    let needle = "is_granted(";
    let mut rest = source;
    while let Some(pos) = rest.find(needle) {
        let after = &rest[pos + needle.len()..];
        let trimmed = after.trim_start();
        if let Some(quote) = trimmed.chars().next().filter(|&c| c == '\'' || c == '"') {
            let inner = &trimmed[quote.len_utf8()..];
            if let Some(end) = inner.find(quote) {
                let role = inner[..end].trim();
                if !role.is_empty() {
                    out.insert(role.to_owned());
                }
            }
        }
        rest = after;
    }
}

pub(crate) fn parse_lit_str(meta: &syn::meta::ParseNestedMeta<'_>) -> Option<String> {
    let val = meta.value().ok()?;
    let lit = val.parse::<syn::LitStr>().ok()?;
    Some(lit.value())
}

pub(crate) fn consume_unknown_meta(meta: &syn::meta::ParseNestedMeta<'_>) {
    if meta.input.peek(syn::Token![=]) {
        if let Ok(val) = meta.value() {
            let type_fork = val.fork();
            if type_fork.parse::<Type>().is_ok()
                && (type_fork.is_empty() || type_fork.peek(syn::Token![,]))
            {
                let _ = val.parse::<Type>();
                return;
            }
            let expr_fork = val.fork();
            if expr_fork.parse::<Expr>().is_ok()
                && (expr_fork.is_empty() || expr_fork.peek(syn::Token![,]))
            {
                let _ = val.parse::<Expr>();
                return;
            }
            while !val.is_empty() && !val.peek(syn::Token![,]) {
                let _ = val
                    .step(|cursor| Ok(((), cursor.token_tree().map_or(*cursor, |(_, next)| next))));
            }
        }
    } else if meta.input.peek(syn::token::Paren) {
        let _ = meta
            .input
            .step(|cursor| Ok(((), cursor.token_tree().map_or(*cursor, |(_, next)| next))));
    }
}

pub(crate) fn type_to_compact_string(ty: &Type) -> String {
    match ty {
        Type::Path(tp) => tp
            .path
            .segments
            .iter()
            .map(|seg| {
                let mut s = seg.ident.to_string();
                if let syn::PathArguments::AngleBracketed(args) = &seg.arguments {
                    let inner: Vec<String> = args
                        .args
                        .iter()
                        .filter_map(|arg| match arg {
                            syn::GenericArgument::Type(t) => Some(type_to_compact_string(t)),
                            _ => None,
                        })
                        .collect();
                    if !inner.is_empty() {
                        s.push('<');
                        s.push_str(&inner.join(", "));
                        s.push('>');
                    }
                }
                s
            })
            .collect::<Vec<_>>()
            .join("::"),
        _ => "unknown".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "veyrheim_cli_index_{label}_{}_{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn indexes_synthetic_project() {
        let root = temp_dir("synth");
        let widget_dir = root.join("src/widget");
        fs::create_dir_all(widget_dir.join("entity")).unwrap();
        fs::create_dir_all(widget_dir.join("mapper")).unwrap();
        fs::create_dir_all(widget_dir.join("provider")).unwrap();
        fs::create_dir_all(widget_dir.join("processor")).unwrap();
        fs::create_dir_all(root.join("migrations")).unwrap();

        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"synth-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .unwrap();

        fs::write(
            widget_dir.join("mod.rs"),
            r#"
#[derive(ApiResource)]
#[api(
    short_name = "Widget",
    path = "/api/widgets",
    operations(
        get(provider = WidgetProvider),
        get_collection(provider = WidgetCollectionProvider),
        post(processor = CreateWidgetProcessor, security = "is_granted('ROLE_EDITOR')"),
    ),
)]
pub struct Widget {
    #[api(read, identifier)]
    pub id: Uuid,
    #[api(read, write)]
    pub name: String,
    #[api(read, write)]
    pub notes: Option<String>,
}

pub struct WidgetStore;
"#,
        )
        .unwrap();

        fs::write(
            widget_dir.join("entity/mod.rs"),
            r#"
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "widgets")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub name: String,
    pub notes: Option<String>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    Owner,
}
"#,
        )
        .unwrap();

        fs::write(
            root.join("migrations/20260101_000001_create_widgets.sql"),
            "CREATE TABLE widgets (id TEXT PRIMARY KEY);\n",
        )
        .unwrap();

        let project = ProjectContext::discover(Some(&root), None).unwrap();
        let index = ProjectIndex::from_project(&project);

        assert_eq!(index.package_name.as_deref(), Some("synth-app"));
        assert!(index.has_orm);
        assert_eq!(index.resource_names(), vec!["Widget"]);
        assert_eq!(index.entity_names(), vec!["Widget"]);
        assert_eq!(index.table_names(), vec!["widgets"]);
        assert!(index.route_paths.contains(&"/api/widgets".to_owned()));
        assert!(index.route_paths.contains(&"/api/widgets/{id}".to_owned()));
        assert!(index.state_types.contains(&"WidgetStore".to_owned()));
        assert!(index.state_types.contains(&"DatabaseConnection".to_owned()));
        assert!(
            index
                .security_attributes
                .contains(&"ROLE_EDITOR".to_owned())
        );
        assert!(index.security_attributes.contains(&"ROLE_ADMIN".to_owned()));
        assert_eq!(index.migrations, vec!["20260101_000001_create_widgets.sql"]);

        let widget = index.find_resource("widget").unwrap();
        assert_eq!(widget.module_name, "widget");
        assert_eq!(widget.id_type, "Uuid");
        assert!(widget.has_entity);
        assert!(widget.has_mapper);
        assert!(widget.has_provider_dir);
        assert!(widget.has_processor_dir);
        assert_eq!(widget.fields.len(), 3);
        assert!(widget.fields[0].is_identifier);
        assert!(widget.fields[2].is_nullable);

        let entity = index.find_entity("widgets").unwrap();
        assert_eq!(entity.name, "Widget");
        assert_eq!(entity.columns.len(), 3);
        assert!(entity.columns[0].is_identifier);
        assert_eq!(entity.relations, vec!["Owner"]);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn indexes_real_korsholm_api_example() {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let project = ProjectContext::discover(Some(workspace_root), Some("korsholm-api")).unwrap();
        let index = ProjectIndex::from_project(&project);

        assert_eq!(index.package_name.as_deref(), Some("korsholm-api"));
        assert!(index.has_orm);

        let product = index
            .find_resource("Product")
            .expect("expected Product resource");
        assert_eq!(product.base_path, "/api/products");
        assert_eq!(product.id_type, "Uuid");
        assert!(product.has_entity);
        assert!(product.has_mapper);

        assert!(index.find_resource("Category").is_some());
        assert!(index.find_resource("Order").is_some());

        let product_entity = index
            .find_entity("products")
            .expect("expected products entity");
        assert_eq!(product_entity.name, "Product");
        assert!(product_entity.relations.contains(&"Category".to_owned()));
        assert!(product_entity.relations.contains(&"Collection".to_owned()));

        assert!(index.route_paths.contains(&"/api/products".to_owned()));
        assert!(index.route_paths.contains(&"/api/products/{id}".to_owned()));
        assert!(
            index
                .route_paths
                .contains(&"/api/carts/{id}/checkout".to_owned())
        );
        assert!(index.state_types.contains(&"DatabaseConnection".to_owned()));
        assert!(index.security_attributes.contains(&"ROLE_ADMIN".to_owned()));
    }
}
