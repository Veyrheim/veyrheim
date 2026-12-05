//! Generator for `veyrheim make:mapper`.

use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::makers::{MakerOutput, format_maker_summary};
use crate::naming::{is_valid_rust_ident, to_pascal_case, to_snake_case};
use crate::scaffold_resource::{FieldSpec, GeneratedFile, write_generated_files};

/// Options for `veyrheim make:mapper`.
#[derive(Debug, Clone)]
pub struct MakeMapperOptions {
    /// Resource name in `PascalCase` (e.g. `Article`).
    pub name: String,
    /// Parent source directory (defaults to `src`).
    pub dir: PathBuf,
    /// Resource fields to map between ORM `entity::Model` and API contract.
    pub fields: Vec<FieldSpec>,
    /// Overwrite existing files if present.
    pub force: bool,
}

/// Renders the explicit mapper file (`src/<snake>/mapper/mod.rs`) without touching disk.
///
/// # Errors
///
/// Returns an error if `opts.name` is not a valid Rust identifier.
pub fn generate_mapper_files(opts: &MakeMapperOptions) -> Result<Vec<GeneratedFile>> {
    let pascal = to_pascal_case(&opts.name);
    if !is_valid_rust_ident(&pascal) {
        bail!("invalid resource name `{}`", opts.name);
    }
    let snake = to_snake_case(&pascal);
    let fields = if opts.fields.is_empty() {
        vec![FieldSpec {
            name: "name".to_owned(),
            rust_type: "String".to_owned(),
        }]
    } else {
        opts.fields.clone()
    };

    let has_iri = fields.iter().any(|f| f.iri_target().is_some());
    let iri_import = if has_iri {
        "use veyrheim::Iri;\n\n"
    } else {
        ""
    };

    let mut s = format!(
        r"//! Explicit mapping between ORM models/columns and [`{pascal}`].

{iri_import}use super::{{{pascal}, {pascal}Filterable, entity}};

/// Maps an ORM [`entity::Model`] into a [`{pascal}`] API resource.
pub fn to_{snake}(model: entity::Model) -> {pascal} {{
    {pascal} {{
        id: model.id,
"
    );
    for field in &fields {
        if field.iri_target().is_some() {
            let col = field.orm_column_name();
            let _ = writeln!(s, "        {}: Iri::from_id(model.{col}),", field.name);
        } else {
            let _ = writeln!(s, "        {name}: model.{name},", name = field.name);
        }
    }
    let _ = writeln!(
        s,
        r"    }}
}}

/// Exhaustive compile-time mapping from [`{pascal}Filterable`] to ORM columns.
pub const fn {snake}_column(prop: {pascal}Filterable) -> entity::Column {{
    match prop {{"
    );
    for field in &fields {
        if field.is_embedded() {
            continue;
        }
        let variant = to_pascal_case(&field.name);
        let col_variant = to_pascal_case(&field.orm_column_name());
        let _ = writeln!(
            s,
            "        {pascal}Filterable::{variant} => entity::Column::{col_variant},"
        );
    }
    s.push_str("    }\n}\n");

    Ok(vec![GeneratedFile {
        relative_path: PathBuf::from(format!("{snake}/mapper/mod.rs")),
        contents: s,
    }])
}

/// Writes the generated mapper file to `opts.dir`.
///
/// # Errors
///
/// Returns an error if validation or writing fails.
pub fn create_mapper(opts: &MakeMapperOptions) -> Result<MakerOutput> {
    let files = generate_mapper_files(opts)?;
    let written = write_generated_files(&opts.dir, &files, opts.force)?;
    let snake = to_snake_case(&to_pascal_case(&opts.name));
    let mut output = MakerOutput {
        written,
        wire_report: None,
        summary: String::new(),
    };
    output.summary = format_maker_summary(
        &output,
        &[format!(
            "Declare `pub mod mapper;` inside `src/{snake}/mod.rs`."
        )],
    );
    Ok(output)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn generates_mapper_with_iri_and_column_match() {
        let opts = MakeMapperOptions {
            name: "Book".to_owned(),
            dir: PathBuf::from("src"),
            fields: FieldSpec::parse_csv("title:String,author:Iri<Author>").unwrap(),
            force: false,
        };
        let files = generate_mapper_files(&opts).unwrap();
        assert_eq!(files[0].relative_path, Path::new("book/mapper/mod.rs"));
        assert!(
            files[0]
                .contents
                .contains("pub fn to_book(model: entity::Model) -> Book")
        );
        assert!(
            files[0]
                .contents
                .contains("author: Iri::from_id(model.author_id),")
        );
        assert!(
            files[0]
                .contents
                .contains("BookFilterable::Author => entity::Column::AuthorId,")
        );
    }
}
