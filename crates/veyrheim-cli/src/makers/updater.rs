//! Pure, idempotent Rust source updaters for adding fields and relations to existing
//! Veyrheim resources, entities, mappers, and processors.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use syn::{Attribute, Fields, Item, ItemEnum, ItemStruct};

use crate::makers::plan::FileEditPlan;
use crate::naming::{to_pascal_case, to_snake_case};
use crate::scaffold_resource::{FieldSpec, render_resource_field};

/// Extracts all named field identifiers from the first struct in `source` carrying
/// `#[derive(... <derive_name> ...)]`.
///
/// # Errors
///
/// Returns an error if `source` fails to parse as Rust or contains no struct deriving
/// `derive_name`.
pub fn parse_existing_struct_fields(source: &str, derive_name: &str) -> Result<Vec<String>> {
    let file = syn::parse_file(source).context("failed to parse Rust source with syn")?;
    let item_struct = find_struct_with_derive(&file.items, derive_name)
        .ok_or_else(|| anyhow::anyhow!("no struct with `#[derive({derive_name})]` found"))?;
    Ok(extract_struct_field_names(item_struct))
}

/// Adds `new_fields` to an existing `#[derive(ApiResource)]` source file, inserting any
/// missing imports and skipping fields that already exist.
///
/// Returns `(updated_source, applied_changes)`.
///
/// # Errors
///
/// Returns an error if `source` fails to parse or does not contain an `ApiResource` struct.
pub fn add_fields_to_resource_source(
    source: &str,
    new_fields: &[FieldSpec],
) -> Result<(String, Vec<String>)> {
    let file = syn::parse_file(source).context("failed to parse resource source")?;
    let item_struct = find_struct_with_derive(&file.items, "ApiResource")
        .ok_or_else(|| anyhow::anyhow!("no struct with `#[derive(ApiResource)]` found"))?;
    let struct_name = item_struct.ident.to_string();
    let existing: BTreeSet<String> = extract_struct_field_names(item_struct)
        .into_iter()
        .collect();

    let mut to_add = Vec::new();
    let mut seen = existing;
    for field in new_fields {
        if seen.insert(field.name.clone()) {
            to_add.push(field.clone());
        }
    }

    if to_add.is_empty() {
        return Ok((source.to_owned(), Vec::new()));
    }

    let mut updated = source.to_owned();
    let mut changes = Vec::new();

    // Ensure chrono imports if needed.
    let need_dt = to_add.iter().any(FieldSpec::needs_chrono_datetime);
    let need_date = to_add.iter().any(FieldSpec::needs_chrono_naive_date);
    updated = ensure_chrono_imports(&updated, need_dt, need_date);

    // Ensure rust_decimal::Decimal import if needed.
    if to_add.iter().any(FieldSpec::needs_decimal) && !updated.contains("rust_decimal::Decimal") {
        updated = insert_import_line(&updated, "use rust_decimal::Decimal;");
    }

    // Ensure uuid::Uuid import if needed.
    if to_add.iter().any(|f| f.inner_type() == "Uuid") && !updated.contains("uuid::Uuid") {
        updated = insert_import_line(&updated, "use uuid::Uuid;");
    }

    // Ensure veyrheim::Iri / veyrheim::Embedded imports if needed.
    let mut veyrheim_needed = Vec::new();
    if to_add.iter().any(FieldSpec::is_embedded) {
        veyrheim_needed.push("Embedded");
    }
    if to_add.iter().any(|f| f.any_iri_target().is_some()) {
        veyrheim_needed.push("Iri");
    }
    if !veyrheim_needed.is_empty() {
        updated = ensure_veyrheim_imports(&updated, &veyrheim_needed);
    }

    let mut lines: Vec<String> = updated.lines().map(ToOwned::to_owned).collect();
    let struct_start = find_struct_decl_line(&lines, &struct_name)
        .ok_or_else(|| anyhow::anyhow!("could not locate `struct {struct_name}` declaration"))?;
    let closing_idx = find_block_closing_line(&lines, struct_start).ok_or_else(|| {
        anyhow::anyhow!("could not locate closing brace of `struct {struct_name}`")
    })?;

    let mut inserted_lines = Vec::new();
    for field in &to_add {
        inserted_lines.push(String::new());
        for line in render_resource_field(field).lines() {
            inserted_lines.push(line.to_owned());
        }
        changes.push(format!("added field `{}: {}`", field.name, field.rust_type));
    }

    for (offset, line) in inserted_lines.into_iter().enumerate() {
        lines.insert(closing_idx + offset, line);
    }

    Ok((join_lines(&lines, source.ends_with('\n')), changes))
}

/// Adds `new_fields` and `new_belongs_to` relations to an existing `SeaORM`
/// `#[derive(DeriveEntityModel)]` source file, skipping already-present columns and relations.
///
/// Returns `(updated_source, applied_changes)`.
///
/// # Errors
///
/// Returns an error if `source` fails to parse or contains no `DeriveEntityModel` struct.
#[allow(clippy::too_many_lines)]
pub fn add_fields_to_entity_source(
    source: &str,
    new_fields: &[FieldSpec],
    new_belongs_to: &[String],
) -> Result<(String, Vec<String>)> {
    let file = syn::parse_file(source).context("failed to parse entity source")?;
    let item_struct = find_struct_with_derive(&file.items, "DeriveEntityModel")
        .ok_or_else(|| anyhow::anyhow!("no struct with `#[derive(DeriveEntityModel)]` found"))?;
    let struct_name = item_struct.ident.to_string();
    let existing_cols: BTreeSet<String> = extract_struct_field_names(item_struct)
        .into_iter()
        .collect();
    let existing_rels: BTreeSet<String> =
        extract_relation_variants(&file.items).into_iter().collect();

    let mut cols_to_add = Vec::new();
    let mut seen_cols = existing_cols;
    for field in new_fields {
        let col = field.orm_column_name();
        if seen_cols.insert(col) {
            cols_to_add.push(field.clone());
        }
    }

    let mut rels_to_add = Vec::new();
    let mut seen_rels = existing_rels;
    for target in new_belongs_to
        .iter()
        .map(String::as_str)
        .chain(new_fields.iter().filter_map(FieldSpec::any_iri_target))
    {
        let pascal = to_pascal_case(target);
        if !pascal.is_empty() && seen_rels.insert(pascal.clone()) {
            rels_to_add.push(pascal);
        }
    }

    if cols_to_add.is_empty() && rels_to_add.is_empty() {
        return Ok((source.to_owned(), Vec::new()));
    }

    let mut updated = source.to_owned();
    let mut changes = Vec::new();

    // Ensure chrono and rust_decimal imports.
    let need_dt = cols_to_add.iter().any(FieldSpec::needs_chrono_datetime);
    let need_date = cols_to_add.iter().any(FieldSpec::needs_chrono_naive_date);
    updated = ensure_chrono_imports(&updated, need_dt, need_date);

    if cols_to_add.iter().any(FieldSpec::needs_decimal)
        && !updated.contains("rust_decimal::Decimal")
    {
        updated = insert_import_line(&updated, "use rust_decimal::Decimal;");
    }

    let mut lines: Vec<String> = updated.lines().map(ToOwned::to_owned).collect();

    if !cols_to_add.is_empty() {
        let struct_start = find_struct_decl_line(&lines, &struct_name).ok_or_else(|| {
            anyhow::anyhow!("could not locate `struct {struct_name}` declaration")
        })?;
        let closing_idx = find_block_closing_line(&lines, struct_start).ok_or_else(|| {
            anyhow::anyhow!("could not locate closing brace of `struct {struct_name}`")
        })?;

        let mut inserted = Vec::new();
        for field in &cols_to_add {
            let col_name = field.orm_column_name();
            let col_type = field.orm_column_type();
            inserted.push(format!("    /// `{col_name}` column."));
            if field.needs_decimal() {
                inserted
                    .push("    #[sea_orm(column_type = \"Decimal(Some((19, 4)))\")]".to_owned());
            }
            inserted.push(format!("    pub {col_name}: {col_type},"));
            changes.push(format!("added column `{col_name}: {col_type}`"));
        }
        for (offset, line) in inserted.into_iter().enumerate() {
            lines.insert(closing_idx + offset, line);
        }
    }

    if !rels_to_add.is_empty()
        && let Some(rel_start) = find_enum_decl_line(&lines, "Relation")
    {
        let mut variant_lines = Vec::new();
        for target_pascal in &rels_to_add {
            let target_snake = to_snake_case(target_pascal);
            variant_lines.push(format!("    /// Belongs-to relation to `{target_pascal}`."));
            variant_lines.push(format!(
                "    #[sea_orm(belongs_to = \"crate::{target_snake}::entity::Entity\", from = \"Column::{target_pascal}Id\", to = \"crate::{target_snake}::entity::Column::Id\")]"
            ));
            variant_lines.push(format!("    {target_pascal},"));
            changes.push(format!("added relation `{target_pascal}`"));
        }

        let rel_line = lines[rel_start].trim().to_owned();
        if rel_line.contains('{') && rel_line.contains('}') {
            // Expand single-line `pub enum Relation {}` into a multiline block.
            let prefix = lines[rel_start]
                .split('{')
                .next()
                .unwrap_or("pub enum Relation ")
                .trim_end();
            lines[rel_start] = format!("{prefix} {{");
            let mut insert_at = rel_start + 1;
            for line in variant_lines {
                lines.insert(insert_at, line);
                insert_at += 1;
            }
            lines.insert(insert_at, "}".to_owned());
        } else if let Some(rel_close) = find_block_closing_line(&lines, rel_start) {
            for (offset, line) in variant_lines.into_iter().enumerate() {
                lines.insert(rel_close + offset, line);
            }
        }
    }

    Ok((join_lines(&lines, source.ends_with('\n')), changes))
}

/// Adds field mappings and filterable column match arms for `new_fields` to an existing
/// `mapper/mod.rs` source file.
///
/// Returns `(updated_source, applied_changes)`.
///
/// # Errors
///
/// Returns an error if `source` fails to parse as valid Rust.
pub fn add_fields_to_mapper_source(
    source: &str,
    pascal: &str,
    new_fields: &[FieldSpec],
) -> Result<(String, Vec<String>)> {
    let _ = syn::parse_file(source).context("failed to parse mapper source")?;
    let snake = to_snake_case(pascal);

    let mut updated = source.to_owned();
    let mut changes = Vec::new();
    let mut need_iri_import = false;

    // 1. Update `to_<snake>` struct literal.
    let mut lines: Vec<String> = updated.lines().map(ToOwned::to_owned).collect();
    if let Some(fn_idx) = lines
        .iter()
        .position(|l| l.contains(&format!("fn to_{snake}(")))
        && let Some(fn_close) = find_block_closing_line(&lines, fn_idx)
        && let Some(lit_offset) = lines[fn_idx..=fn_close]
            .iter()
            .position(|l| l.trim_start().starts_with(&format!("{pascal} {{")))
    {
        let lit_start = fn_idx + lit_offset;
        if let Some(lit_close) = find_block_closing_line(&lines, lit_start) {
            let block_body = lines[lit_start..=lit_close].join("\n");
            let mut inserted = Vec::new();
            for field in new_fields {
                let needle = format!("{}:", field.name);
                if block_body
                    .lines()
                    .any(|l| l.trim_start().starts_with(&needle))
                {
                    continue;
                }
                if field.iri_target().is_some() {
                    need_iri_import = true;
                    let col = field.orm_column_name();
                    inserted.push(format!(
                        "        {}: Iri::from_id(model.{col}),",
                        field.name
                    ));
                } else if field.is_option_iri() {
                    need_iri_import = true;
                    let col = field.orm_column_name();
                    inserted.push(format!(
                        "        {}: model.{col}.map(Iri::from_id),",
                        field.name
                    ));
                } else {
                    inserted.push(format!("        {name}: model.{name},", name = field.name));
                }
                changes.push(format!("mapped `{}` in `to_{snake}`", field.name));
            }
            for (offset, line) in inserted.into_iter().enumerate() {
                lines.insert(lit_close + offset, line);
            }
        }
    }

    // 2. Update `<snake>_column` match arms.
    if let Some(fn_idx) = lines
        .iter()
        .position(|l| l.contains(&format!("fn {snake}_column(")))
        && let Some(fn_close) = find_block_closing_line(&lines, fn_idx)
        && let Some(match_offset) = lines[fn_idx..=fn_close]
            .iter()
            .position(|l| l.trim_start().starts_with("match prop"))
    {
        let match_start = fn_idx + match_offset;
        if let Some(match_close) = find_block_closing_line(&lines, match_start) {
            let match_body = lines[match_start..=match_close].join("\n");
            let mut inserted = Vec::new();
            for field in new_fields {
                if field.is_embedded() || field.is_json_value() {
                    continue;
                }
                let variant = to_pascal_case(&field.name);
                let col_variant = to_pascal_case(&field.orm_column_name());
                let arm_prefix = format!("{pascal}Filterable::{variant}");
                if match_body.contains(&arm_prefix) {
                    continue;
                }
                inserted.push(format!(
                    "        {pascal}Filterable::{variant} => entity::Column::{col_variant},"
                ));
                changes.push(format!(
                    "mapped `{pascal}Filterable::{variant}` in `{snake}_column`"
                ));
            }
            for (offset, line) in inserted.into_iter().enumerate() {
                lines.insert(match_close + offset, line);
            }
        }
    }

    if changes.is_empty() {
        return Ok((source.to_owned(), Vec::new()));
    }

    updated = join_lines(&lines, source.ends_with('\n'));
    if need_iri_import && !updated.contains("use veyrheim::Iri;") {
        updated = insert_import_before_super(&updated, "use veyrheim::Iri;");
    }

    Ok((updated, changes))
}

/// Adds `Set(...)` field assignments inside `entity::ActiveModel { ... }` in an existing ORM
/// create or update processor file, skipping columns already assigned.
///
/// Returns `(updated_source, applied_changes)`.
///
/// # Errors
///
/// Returns an error if `source` fails to parse as valid Rust.
pub fn add_fields_to_processor_source(
    source: &str,
    snake: &str,
    new_fields: &[FieldSpec],
) -> Result<(String, Vec<String>)> {
    let _ = syn::parse_file(source).context("failed to parse processor source")?;
    let mut lines: Vec<String> = source.lines().map(ToOwned::to_owned).collect();

    let Some(start_idx) = lines
        .iter()
        .position(|l| l.contains("entity::ActiveModel {"))
    else {
        return Ok((source.to_owned(), Vec::new()));
    };
    let Some(close_idx) = find_block_closing_line(&lines, start_idx) else {
        return Ok((source.to_owned(), Vec::new()));
    };

    let block_body = lines[start_idx..=close_idx].join("\n");
    let mut inserted = Vec::new();
    let mut changes = Vec::new();

    for field in new_fields {
        let col = field.orm_column_name();
        let needle = format!("{col}:");
        if block_body
            .lines()
            .any(|l| l.trim_start().starts_with(&needle))
        {
            continue;
        }
        let line = if field.iri_target().is_some() {
            format!("            {col}: Set({snake}.{}.extract()?),", field.name)
        } else if field.is_option_iri() {
            format!(
                "            {col}: Set({snake}.{}.map(|v| v.extract()).transpose()?),",
                field.name
            )
        } else {
            format!("            {col}: Set({snake}.{}),", field.name)
        };
        inserted.push(line);
        changes.push(format!("assigned `{col}` in `ActiveModel`"));
    }

    if inserted.is_empty() {
        return Ok((source.to_owned(), Vec::new()));
    }

    for (offset, line) in inserted.into_iter().enumerate() {
        lines.insert(close_idx + offset, line);
    }

    Ok((join_lines(&lines, source.ends_with('\n')), changes))
}

/// Plans an in-place update adding `new_fields` to an existing resource slice under `dir`.
///
/// Reads `<dir>/<snake>/mod.rs` (required) and patches any existing sibling ORM files
/// (`entity/mod.rs`, `mapper/mod.rs`, `processor/create.rs`, `processor/update.rs`).
///
/// # Errors
///
/// Returns an error if `<dir>/<snake>/mod.rs` does not exist or any target file fails to parse.
pub fn plan_resource_update(
    dir: &Path,
    name: &str,
    new_fields: &[FieldSpec],
) -> Result<FileEditPlan> {
    let pascal = to_pascal_case(name);
    let snake = to_snake_case(&pascal);
    let root = dir.join(&snake);
    let mod_rs = root.join("mod.rs");

    if !mod_rs.exists() {
        bail!("resource `{pascal}` not found at `{}`", mod_rs.display());
    }

    let mut plan = FileEditPlan::new(format!("Update resource `{pascal}`"));
    let mod_before = fs::read_to_string(&mod_rs)
        .with_context(|| format!("failed to read `{}`", mod_rs.display()))?;
    let (mod_after, mod_changes) = add_fields_to_resource_source(&mod_before, new_fields)?;
    if mod_after != mod_before {
        plan.add_modify(mod_rs, mod_before, mod_after, mod_changes);
    }

    let mut touched_entity = false;
    let entity_rs = root.join("entity/mod.rs");
    if entity_rs.exists() {
        let before = fs::read_to_string(&entity_rs)
            .with_context(|| format!("failed to read `{}`", entity_rs.display()))?;
        let (after, changes) = add_fields_to_entity_source(&before, new_fields, &[])?;
        if after != before {
            touched_entity = true;
            plan.add_modify(entity_rs, before, after, changes);
        }
    }

    let mapper_rs = root.join("mapper/mod.rs");
    if mapper_rs.exists() {
        let before = fs::read_to_string(&mapper_rs)
            .with_context(|| format!("failed to read `{}`", mapper_rs.display()))?;
        let (after, changes) = add_fields_to_mapper_source(&before, &pascal, new_fields)?;
        if after != before {
            plan.add_modify(mapper_rs, before, after, changes);
        }
    }

    for proc_file in ["processor/create.rs", "processor/update.rs"] {
        let path = root.join(proc_file);
        if path.exists() {
            let before = fs::read_to_string(&path)
                .with_context(|| format!("failed to read `{}`", path.display()))?;
            let (after, changes) = add_fields_to_processor_source(&before, &snake, new_fields)?;
            if after != before {
                plan.add_modify(path, before, after, changes);
            }
        }
    }

    if touched_entity {
        plan.add_next_step(
            "Run `veyrheim migrations:diff` to generate a SQL migration for the new columns.",
        );
    }

    Ok(plan)
}

/// Plans an in-place update adding `new_fields` and `belongs_to` relations to an existing
/// `SeaORM` entity under `<dir>/<snake>/entity/mod.rs`.
///
/// # Errors
///
/// Returns an error if the entity file does not exist or fails to parse.
pub fn plan_entity_update(
    dir: &Path,
    name: &str,
    new_fields: &[FieldSpec],
    belongs_to: &[String],
) -> Result<FileEditPlan> {
    let pascal = to_pascal_case(name);
    let snake = to_snake_case(&pascal);
    let entity_rs = dir.join(&snake).join("entity/mod.rs");

    if !entity_rs.exists() {
        bail!("entity `{pascal}` not found at `{}`", entity_rs.display());
    }

    let mut plan = FileEditPlan::new(format!("Update entity `{pascal}`"));
    let before = fs::read_to_string(&entity_rs)
        .with_context(|| format!("failed to read `{}`", entity_rs.display()))?;
    let (after, changes) = add_fields_to_entity_source(&before, new_fields, belongs_to)?;
    if after != before {
        plan.add_modify(entity_rs, before, after, changes);
        plan.add_next_step(
            "Run `veyrheim migrations:diff` to generate a SQL migration for the updated entity.",
        );
    }

    Ok(plan)
}

fn find_struct_with_derive<'a>(items: &'a [Item], derive_name: &str) -> Option<&'a ItemStruct> {
    items.iter().find_map(|item| {
        if let Item::Struct(item_struct) = item
            && has_derive(&item_struct.attrs, derive_name)
        {
            Some(item_struct)
        } else {
            None
        }
    })
}

fn has_derive(attrs: &[Attribute], target: &str) -> bool {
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

fn extract_struct_field_names(item_struct: &ItemStruct) -> Vec<String> {
    let Fields::Named(named) = &item_struct.fields else {
        return Vec::new();
    };
    named
        .named
        .iter()
        .filter_map(|f| f.ident.as_ref().map(ToString::to_string))
        .collect()
}

fn extract_relation_variants(items: &[Item]) -> Vec<String> {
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

fn find_struct_decl_line(lines: &[String], struct_name: &str) -> Option<usize> {
    let pub_pat = format!("pub struct {struct_name}");
    let priv_pat = format!("struct {struct_name}");
    lines.iter().position(|line| {
        let trimmed = line.trim_start();
        trimmed.starts_with(&pub_pat) || trimmed.starts_with(&priv_pat)
    })
}

fn find_enum_decl_line(lines: &[String], enum_name: &str) -> Option<usize> {
    let pub_pat = format!("pub enum {enum_name}");
    let priv_pat = format!("enum {enum_name}");
    lines.iter().position(|line| {
        let trimmed = line.trim_start();
        trimmed.starts_with(&pub_pat) || trimmed.starts_with(&priv_pat)
    })
}

fn find_block_closing_line(lines: &[String], start_idx: usize) -> Option<usize> {
    let mut depth: i32 = 0;
    let mut saw_open = false;

    for (idx, line) in lines.iter().enumerate().skip(start_idx) {
        let mut in_string = false;
        let mut prev_escape = false;
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if in_string {
                if prev_escape {
                    prev_escape = false;
                } else if b == b'\\' {
                    prev_escape = true;
                } else if b == b'"' {
                    in_string = false;
                }
                i += 1;
                continue;
            }
            if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                break;
            }
            if b == b'"' {
                in_string = true;
            } else if b == b'{' {
                depth += 1;
                saw_open = true;
            } else if b == b'}' {
                depth -= 1;
                if saw_open && depth == 0 {
                    return Some(idx);
                }
            }
            i += 1;
        }
    }

    None
}

fn ensure_chrono_imports(source: &str, need_dt: bool, need_date: bool) -> String {
    if !need_dt && !need_date {
        return source.to_owned();
    }

    let mut lines: Vec<String> = source.lines().map(ToOwned::to_owned).collect();
    if let Some(idx) = lines
        .iter()
        .position(|l| l.trim_start().starts_with("use chrono::"))
    {
        let existing = lines[idx].trim();
        let mut items = BTreeSet::new();
        if existing.contains("DateTime") || need_dt {
            items.insert("DateTime");
            items.insert("Utc");
        }
        if existing.contains("NaiveDate") || need_date {
            items.insert("NaiveDate");
        }
        if existing.contains("Utc") {
            items.insert("Utc");
        }
        let joined: Vec<&str> = items.into_iter().collect();
        lines[idx] = if joined.len() == 1 {
            format!("use chrono::{};", joined[0])
        } else {
            format!("use chrono::{{{}}};", joined.join(", "))
        };
        return join_lines(&lines, source.ends_with('\n'));
    }

    let import = match (need_dt, need_date) {
        (true, true) => "use chrono::{DateTime, NaiveDate, Utc};",
        (true, false) => "use chrono::{DateTime, Utc};",
        (false, true) => "use chrono::NaiveDate;",
        (false, false) => return source.to_owned(),
    };
    insert_import_line(source, import)
}

fn ensure_veyrheim_imports(source: &str, needed: &[&str]) -> String {
    let mut lines: Vec<String> = source.lines().map(ToOwned::to_owned).collect();

    if let Some(idx) = lines
        .iter()
        .position(|l| l.trim_start().starts_with("use veyrheim::"))
    {
        let trimmed = lines[idx].trim();
        let mut items = BTreeSet::new();
        if let Some(inner) = trimmed
            .strip_prefix("use veyrheim::{")
            .and_then(|rest| rest.strip_suffix("};"))
        {
            for part in inner.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                items.insert(part.to_owned());
            }
        } else if let Some(single) = trimmed
            .strip_prefix("use veyrheim::")
            .and_then(|rest| rest.strip_suffix(';'))
        {
            items.insert(single.trim().to_owned());
        }

        for &item in needed {
            items.insert(item.to_owned());
        }

        let ordered: Vec<String> = items.into_iter().collect();
        lines[idx] = if ordered.len() == 1 {
            format!("use veyrheim::{};", ordered[0])
        } else {
            format!("use veyrheim::{{{}}};", ordered.join(", "))
        };
        return join_lines(&lines, source.ends_with('\n'));
    }

    let mut out = source.to_owned();
    for &item in needed {
        let mut stmt = String::new();
        let _ = write!(stmt, "use veyrheim::{item};");
        if !out.contains(&stmt) {
            out = insert_import_line(&out, &stmt);
        }
    }
    out
}

fn insert_import_line(source: &str, import_line: &str) -> String {
    if source.lines().any(|l| l.trim() == import_line) {
        return source.to_owned();
    }
    let mut lines: Vec<String> = source.lines().map(ToOwned::to_owned).collect();

    if let Some(first_use) = lines
        .iter()
        .position(|l| l.trim_start().starts_with("use "))
    {
        lines.insert(first_use, import_line.to_owned());
        return join_lines(&lines, source.ends_with('\n'));
    }

    let mut insert_idx = 0;
    while insert_idx < lines.len()
        && (lines[insert_idx].trim_start().starts_with("//!")
            || lines[insert_idx].trim_start().starts_with("pub mod ")
            || lines[insert_idx].trim().is_empty())
    {
        insert_idx += 1;
    }
    lines.insert(insert_idx, import_line.to_owned());
    join_lines(&lines, source.ends_with('\n'))
}

fn insert_import_before_super(source: &str, import_line: &str) -> String {
    if source.lines().any(|l| l.trim() == import_line) {
        return source.to_owned();
    }
    let mut lines: Vec<String> = source.lines().map(ToOwned::to_owned).collect();
    if let Some(super_idx) = lines
        .iter()
        .position(|l| l.trim_start().starts_with("use super::"))
    {
        lines.insert(super_idx, String::new());
        lines.insert(super_idx, import_line.to_owned());
        return join_lines(&lines, source.ends_with('\n'));
    }
    insert_import_line(source, import_line)
}

fn join_lines(lines: &[String], trailing_newline: bool) -> String {
    let mut out = lines.join("\n");
    if trailing_newline || !out.is_empty() {
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::console::Console;
    use crate::makers::entity::{MakeEntityOptions, create_entity};
    use crate::prompt::NonInteractivePrompter;
    use crate::scaffold_resource::{MakeResourceOptions, OperationKind, create_resource};

    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "veyrheim_cli_updater_{label}_{}_{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn updates_orm_resource_slice_cleanly_and_is_idempotent() {
        let root = temp_dir("orm_resource");
        let src_dir = root.join("src");

        create_resource(&MakeResourceOptions {
            name: "Book".to_owned(),
            path: None,
            dir: src_dir.clone(),
            operations: OperationKind::ALL.to_vec(),
            fields: FieldSpec::parse_csv("title:String").unwrap(),
            force: false,
        })
        .unwrap();

        let new_fields = FieldSpec::parse_csv(
            "isbn:String,author:Iri<Author>,published_at:Option<DateTime<Utc>>",
        )
        .unwrap();

        let plan = plan_resource_update(&src_dir, "Book", &new_fields).unwrap();
        assert_eq!(plan.edits.len(), 5);

        let mut prompter = NonInteractivePrompter;
        let outcome = plan
            .confirm_and_apply(&mut prompter, &Console::plain(), false, true)
            .unwrap();
        assert!(outcome.applied);
        assert_eq!(outcome.modified.len(), 5);

        // Verify every updated file parses cleanly with syn and has expected additions.
        for path in &outcome.modified {
            let contents = fs::read_to_string(path).unwrap();
            syn::parse_file(&contents)
                .unwrap_or_else(|err| panic!("failed to parse {}: {err}", path.display()));
        }

        let mod_rs = fs::read_to_string(src_dir.join("book/mod.rs")).unwrap();
        assert!(mod_rs.contains("use chrono::{DateTime, Utc};"));
        assert!(mod_rs.contains("use veyrheim::{ApiResource, Iri};"));
        assert!(mod_rs.contains("pub isbn: String,"));
        assert!(mod_rs.contains("pub author: Iri<Author>,"));
        assert!(mod_rs.contains("pub published_at: Option<DateTime<Utc>>,"));

        let entity_rs = fs::read_to_string(src_dir.join("book/entity/mod.rs")).unwrap();
        assert!(entity_rs.contains("use chrono::{DateTime, Utc};"));
        assert!(entity_rs.contains("pub isbn: String,"));
        assert!(entity_rs.contains("pub author_id: Uuid,"));
        assert!(entity_rs.contains("pub published_at: Option<DateTime<Utc>>,"));
        assert!(entity_rs.contains("belongs_to = \"crate::author::entity::Entity\""));

        let mapper_rs = fs::read_to_string(src_dir.join("book/mapper/mod.rs")).unwrap();
        assert!(mapper_rs.contains("use veyrheim::Iri;"));
        assert!(mapper_rs.contains("isbn: model.isbn,"));
        assert!(mapper_rs.contains("author: Iri::from_id(model.author_id),"));
        assert!(mapper_rs.contains("BookFilterable::Author => entity::Column::AuthorId,"));

        let create_rs = fs::read_to_string(src_dir.join("book/processor/create.rs")).unwrap();
        assert!(create_rs.contains("isbn: Set(book.isbn),"));
        assert!(create_rs.contains("author_id: Set(book.author.extract()?),"));
        assert!(create_rs.contains("published_at: Set(book.published_at),"));

        let update_rs = fs::read_to_string(src_dir.join("book/processor/update.rs")).unwrap();
        assert!(update_rs.contains("author_id: Set(book.author.extract()?),"));

        // Re-running the same update is a pure no-op.
        let plan_again = plan_resource_update(&src_dir, "Book", &new_fields).unwrap();
        assert!(plan_again.is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn updates_standalone_entity_expanding_empty_relation_enum() {
        let root = temp_dir("standalone_entity");
        let src_dir = root.join("src");

        create_entity(&MakeEntityOptions {
            name: "Review".to_owned(),
            table_name: Some("reviews".to_owned()),
            dir: src_dir.clone(),
            fields: FieldSpec::parse_csv("rating:i32").unwrap(),
            belongs_to: Vec::new(),
            force: false,
        })
        .unwrap();

        let new_fields = FieldSpec::parse_csv("body:Option<String>,book:Iri<Book>").unwrap();
        let plan =
            plan_entity_update(&src_dir, "Review", &new_fields, &["Author".to_owned()]).unwrap();
        assert_eq!(plan.edits.len(), 1);

        let mut prompter = NonInteractivePrompter;
        let outcome = plan
            .confirm_and_apply(&mut prompter, &Console::plain(), false, true)
            .unwrap();
        assert!(outcome.applied);

        let entity_rs = fs::read_to_string(src_dir.join("review/entity/mod.rs")).unwrap();
        syn::parse_file(&entity_rs).unwrap();
        assert!(entity_rs.contains("pub body: Option<String>,"));
        assert!(entity_rs.contains("pub book_id: Uuid,"));
        assert!(entity_rs.contains("Author,"));
        assert!(entity_rs.contains("Book,"));

        // Idempotent second run.
        let plan_again =
            plan_entity_update(&src_dir, "Review", &new_fields, &["Author".to_owned()]).unwrap();
        assert!(plan_again.is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn parses_existing_struct_fields_for_api_resource() {
        let src = r"
#[derive(ApiResource)]
pub struct Book {
    pub id: Uuid,
    pub title: String,
    pub pages: i32,
}
";
        let fields = parse_existing_struct_fields(src, "ApiResource").unwrap();
        assert_eq!(fields, vec!["id", "title", "pages"]);
    }
}
