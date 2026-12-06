//! Pure, idempotent Rust source updaters for adding fields and relations to existing
//! Veyrheim resources, entities, mappers, and processors.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use syn::{Attribute, Fields, Item, ItemEnum, ItemStruct};

use crate::db::DbBackendKind;
use crate::makers::entity::{
    EntityColumn, EntityColumnKind, EntityRelationSpec, RelatedImplSpec, SeaOrmRelationVariant,
    lower_entity_relations, stage_inverse_and_pivot_edits,
};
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
    updated = ensure_chrono_imports(&updated, need_dt, need_date, false);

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

    for field in &to_add {
        if let Some(target) = field.any_relation_target()
            && target != struct_name
            && !target.contains("::")
        {
            let target_snake = to_snake_case(target);
            let import_line = format!("use crate::{target_snake}::{target};");
            updated = insert_import_line(&updated, &import_line);
        }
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

/// Adds typed [`EntityColumn`]s, [`SeaOrmRelationVariant`]s, and [`RelatedImplSpec`] blocks to an
/// existing `SeaORM` `#[derive(DeriveEntityModel)]` source file, skipping already-present columns,
/// relation variants, and `impl Related<same_target> for Entity` blocks.
///
/// Automatically ensures `chrono` and `rust_decimal::Decimal` imports and drops `Eq` from
/// `#[derive(... DeriveEntityModel ...)]` when a floating-point column is added.
///
/// Returns `(updated_source, applied_changes)`.
///
/// # Errors
///
/// Returns an error if `source` fails to parse or contains no `DeriveEntityModel` struct.
#[allow(clippy::too_many_lines)]
pub fn add_entity_changes_to_source(
    source: &str,
    columns: &[EntityColumn],
    relations: &[SeaOrmRelationVariant],
    related_impls: &[RelatedImplSpec],
    backend: DbBackendKind,
) -> Result<(String, Vec<String>)> {
    let file = syn::parse_file(source).context("failed to parse entity source")?;
    let item_struct = find_struct_with_derive(&file.items, "DeriveEntityModel")
        .ok_or_else(|| anyhow::anyhow!("no struct with `#[derive(DeriveEntityModel)]` found"))?;
    let struct_name = item_struct.ident.to_string();

    let mut seen_cols: BTreeSet<String> = extract_struct_field_names(item_struct)
        .into_iter()
        .collect();
    let mut cols_to_add = Vec::new();
    for col in columns {
        if seen_cols.insert(col.name.clone()) {
            cols_to_add.push(col.clone());
        }
    }

    let mut seen_rels: BTreeSet<String> =
        extract_relation_variants(&file.items).into_iter().collect();
    let mut rels_to_add = Vec::new();
    for rel in relations {
        if seen_rels.insert(rel.variant_name().to_owned()) {
            rels_to_add.push(rel.clone());
        }
    }

    let mut seen_related: BTreeSet<String> = extract_related_targets(&file.items);
    let mut related_to_add = Vec::new();
    for spec in related_impls {
        let normalized = normalize_type_path(spec.target_entity_path());
        if seen_related.insert(normalized) {
            related_to_add.push(spec.clone());
        }
    }

    if cols_to_add.is_empty() && rels_to_add.is_empty() && related_to_add.is_empty() {
        return Ok((source.to_owned(), Vec::new()));
    }

    let mut updated = source.to_owned();
    let mut changes = Vec::new();

    // Ensure chrono and rust_decimal imports.
    let need_dt = cols_to_add.iter().any(EntityColumn::needs_chrono_datetime);
    let need_date = cols_to_add
        .iter()
        .any(EntityColumn::needs_chrono_naive_date);
    let need_time = cols_to_add
        .iter()
        .any(EntityColumn::needs_chrono_naive_time);
    updated = ensure_chrono_imports(&updated, need_dt, need_date, need_time);

    if cols_to_add.iter().any(EntityColumn::needs_decimal)
        && !updated.contains("rust_decimal::Decimal")
    {
        updated = insert_import_line(&updated, "use rust_decimal::Decimal;");
    }

    let mut lines: Vec<String> = updated.lines().map(ToOwned::to_owned).collect();

    if cols_to_add.iter().any(EntityColumn::is_float) {
        drop_eq_from_entity_derive(&mut lines);
    }

    if !cols_to_add.is_empty() {
        let struct_start = find_struct_decl_line(&lines, &struct_name).ok_or_else(|| {
            anyhow::anyhow!("could not locate `struct {struct_name}` declaration")
        })?;
        let closing_idx = find_block_closing_line(&lines, struct_start).ok_or_else(|| {
            anyhow::anyhow!("could not locate closing brace of `struct {struct_name}`")
        })?;

        let mut inserted = Vec::new();
        for col in &cols_to_add {
            let col_type = col.rust_type();
            inserted.push(format!("    /// `{}` column.", col.name));
            if let Some(attr) = col.sea_orm_attr(backend) {
                inserted.push(format!("    {attr}"));
            }
            inserted.push(format!("    pub {}: {col_type},", col.name));
            changes.push(format!("added column `{}: {col_type}`", col.name));
        }
        for (offset, line) in inserted.into_iter().enumerate() {
            lines.insert(closing_idx + offset, line);
        }
    }

    if !rels_to_add.is_empty()
        && let Some(rel_start) = find_enum_decl_line(&lines, "Relation")
    {
        let mut variant_lines = Vec::new();
        for rel in &rels_to_add {
            variant_lines.extend(rel.render_lines());
            changes.push(format!("added relation `{}`", rel.variant_name()));
        }

        let rel_line = lines[rel_start].trim().to_owned();
        if rel_line.contains('{') && rel_line.contains('}') {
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

    if !related_to_add.is_empty() {
        let insert_idx = lines
            .iter()
            .position(|l| l.trim_start().starts_with("impl ActiveModelBehavior"))
            .unwrap_or(lines.len());
        let mut block_lines = Vec::new();
        for spec in &related_to_add {
            for line in spec.render_block().lines() {
                block_lines.push(line.to_owned());
            }
            block_lines.push(String::new());
            changes.push(format!(
                "added `impl Related<{}>`",
                spec.target_entity_path()
            ));
        }
        for (offset, line) in block_lines.into_iter().enumerate() {
            lines.insert(insert_idx + offset, line);
        }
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
pub fn add_fields_to_entity_source(
    source: &str,
    new_fields: &[FieldSpec],
    new_belongs_to: &[String],
) -> Result<(String, Vec<String>)> {
    let columns: Vec<EntityColumn> = new_fields
        .iter()
        .map(EntityColumn::from_field_spec)
        .collect();

    let mut relations = Vec::new();
    let mut seen_targets = BTreeSet::new();
    for target in new_belongs_to
        .iter()
        .map(String::as_str)
        .chain(new_fields.iter().filter_map(FieldSpec::any_iri_target))
    {
        let pascal = to_pascal_case(target);
        if !pascal.is_empty() && seen_targets.insert(pascal.clone()) {
            let snake = to_snake_case(&pascal);
            relations.push(SeaOrmRelationVariant::BelongsTo {
                variant: pascal.clone(),
                target_entity_path: format!("crate::{snake}::entity::Entity"),
                from_column_variant: format!("{pascal}Id"),
                to_column_variant: "Id".to_owned(),
                on_delete: None,
            });
        }
    }

    add_entity_changes_to_source(source, &columns, &relations, &[], DbBackendKind::Sqlite)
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

    let need_utc_import = update_orm_mutable_active_models(&mut lines, new_fields, &mut changes);

    if changes.is_empty() {
        return Ok((source.to_owned(), Vec::new()));
    }

    updated = join_lines(&lines, source.ends_with('\n'));
    if need_utc_import && !updated.contains("chrono::Utc") {
        updated = insert_import_line(&updated, "use chrono::Utc;");
    }
    if need_iri_import && !updated.contains("Iri") {
        updated = ensure_veyrheim_imports(&updated, &["Iri"]);
    }

    Ok((updated, changes))
}

fn update_orm_mutable_active_models(
    lines: &mut Vec<String>,
    new_fields: &[FieldSpec],
    changes: &mut Vec<String>,
) -> bool {
    let mut need_utc_import = false;
    for (fn_marker, is_create) in [
        ("fn into_create_model(", true),
        ("fn into_update_model(", false),
    ] {
        if let Some(fn_idx) = lines.iter().position(|l| l.contains(fn_marker))
            && let Some(fn_close) = find_block_closing_line(lines, fn_idx)
            && let Some(am_offset) = lines[fn_idx..=fn_close]
                .iter()
                .position(|l| l.contains("entity::ActiveModel {"))
        {
            let am_start = fn_idx + am_offset;
            if let Some(am_close) = find_block_closing_line(lines, am_start) {
                let block_body = lines[am_start..=am_close].join("\n");
                let mut inserted = Vec::new();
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
                        format!("            {col}: Set(self.{}.into_id()),", field.name)
                    } else if field.is_option_iri() {
                        format!(
                            "            {col}: Set(self.{}.map(Iri::into_id)),",
                            field.name
                        )
                    } else if is_create && field.is_datetime() {
                        need_utc_import = true;
                        format!("            {col}: Set(Utc::now()),")
                    } else {
                        format!("            {col}: Set(self.{}),", field.name)
                    };
                    inserted.push(line);
                    changes.push(format!("assigned `{col}` in `OrmMutableResource`"));
                }
                for (offset, line) in inserted.into_iter().enumerate() {
                    lines.insert(am_close + offset, line);
                }
            }
        }
    }
    need_utc_import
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
            format!("            {col}: Set({snake}.{}.into_id()),", field.name)
        } else if field.is_option_iri() {
            format!(
                "            {col}: Set({snake}.{}.map(veyrheim::Iri::into_id)),",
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

/// Plans an in-place update adding typed columns, relations, inverse entity patches, and
/// `ManyToMany` pivot entities in a single [`FileEditPlan`].
///
/// # Errors
///
/// Returns an error if the entity file does not exist or any affected file fails to read or parse.
pub fn plan_entity_changes(
    dir: &Path,
    name: &str,
    db_backend: DbBackendKind,
    new_columns: &[EntityColumn],
    new_relations: &[EntityRelationSpec],
) -> Result<FileEditPlan> {
    let pascal = to_pascal_case(name);
    let snake = to_snake_case(&pascal);
    let entity_rs = dir.join(&snake).join("entity/mod.rs");

    if !entity_rs.exists() {
        bail!("entity `{pascal}` not found at `{}`", entity_rs.display());
    }

    let lowered = lower_entity_relations(dir, &pascal, new_relations);
    let mut combined_columns = new_columns.to_vec();
    combined_columns.extend(lowered.primary_columns.iter().cloned());

    let mut plan = FileEditPlan::new(format!("Update entity `{pascal}`"));
    let before = fs::read_to_string(&entity_rs)
        .with_context(|| format!("failed to read `{}`", entity_rs.display()))?;
    let (after, changes) = add_entity_changes_to_source(
        &before,
        &combined_columns,
        &lowered.primary_relations,
        &lowered.primary_related_impls,
        db_backend,
    )?;
    if after != before {
        plan.add_modify(entity_rs, before, after, changes);
    }

    stage_inverse_and_pivot_edits(&mut plan, dir, &pascal, &lowered, db_backend)?;

    if !plan.is_empty() {
        if combined_columns
            .iter()
            .any(|c| matches!(c.kind, EntityColumnKind::Array))
        {
            plan.add_next_step(
                "Ensure the `postgres-array` feature is enabled on `sea-orm` in `Cargo.toml`.",
            );
        }
        plan.add_next_step(
            "Run `veyrheim migrations:diff` to generate a SQL migration for the updated entity.",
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

fn extract_related_targets(items: &[Item]) -> BTreeSet<String> {
    let mut targets = BTreeSet::new();
    for item in items {
        let Item::Impl(item_impl) = item else {
            continue;
        };
        let Some((trait_path, _)) = &item_impl.trait_ else {
            continue;
        };
        let Some(last_seg) = trait_path.segments.last() else {
            continue;
        };
        if last_seg.ident != "Related" {
            continue;
        }
        if let syn::PathArguments::AngleBracketed(args) = &last_seg.arguments
            && let Some(syn::GenericArgument::Type(target_ty)) = args.args.first()
        {
            let compact = compact_syn_type(target_ty);
            if !compact.is_empty() {
                targets.insert(normalize_type_path(&compact));
            }
        }
    }
    targets
}

fn compact_syn_type(ty: &syn::Type) -> String {
    match ty {
        syn::Type::Path(tp) => tp
            .path
            .segments
            .iter()
            .map(|seg| seg.ident.to_string())
            .collect::<Vec<_>>()
            .join("::"),
        _ => String::new(),
    }
}

fn normalize_type_path(path: &str) -> String {
    path.chars().filter(|c| !c.is_whitespace()).collect()
}

fn drop_eq_from_entity_derive(lines: &mut [String]) {
    for line in lines.iter_mut() {
        let trimmed = line.trim();
        if !trimmed.starts_with("#[derive(") || !trimmed.contains("DeriveEntityModel") {
            continue;
        }
        let Some(start) = line.find("#[derive(") else {
            continue;
        };
        let after_open = start + "#[derive(".len();
        let Some(rel_end) = line[after_open..].find(")]") else {
            continue;
        };
        let end = after_open + rel_end;
        let traits: Vec<&str> = line[after_open..end]
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty() && *t != "Eq")
            .collect();
        *line = format!(
            "{}#[derive({})]{}",
            &line[..start],
            traits.join(", "),
            &line[end + ")]".len()..]
        );
        break;
    }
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

fn ensure_chrono_imports(source: &str, need_dt: bool, need_date: bool, need_time: bool) -> String {
    if !need_dt && !need_date && !need_time {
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
        if existing.contains("NaiveTime") || need_time {
            items.insert("NaiveTime");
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

    let mut items = BTreeSet::new();
    if need_dt {
        items.insert("DateTime");
        items.insert("Utc");
    }
    if need_date {
        items.insert("NaiveDate");
    }
    if need_time {
        items.insert("NaiveTime");
    }
    let joined: Vec<&str> = items.into_iter().collect();
    let import = if joined.len() == 1 {
        format!("use chrono::{};", joined[0])
    } else {
        format!("use chrono::{{{}}};", joined.join(", "))
    };
    insert_import_line(source, &import)
}

fn ensure_veyrheim_imports(source: &str, needed: &[&str]) -> String {
    let mut lines: Vec<String> = source.lines().map(ToOwned::to_owned).collect();

    if let Some(idx) = lines.iter().position(|l| {
        let t = l.trim();
        t.strip_prefix("use veyrheim::")
            .is_some_and(|rest| !rest.contains("::"))
    }) {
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
        assert_eq!(plan.edits.len(), 3);

        let mut prompter = NonInteractivePrompter;
        let outcome = plan
            .confirm_and_apply(&mut prompter, &Console::plain(), false, true)
            .unwrap();
        assert!(outcome.applied);
        assert_eq!(outcome.modified.len(), 3);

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
        assert!(mapper_rs.contains("Iri"));
        assert!(mapper_rs.contains("isbn: model.isbn,"));
        assert!(mapper_rs.contains("author: Iri::from_id(model.author_id),"));
        assert!(mapper_rs.contains("BookFilterable::Author => entity::Column::AuthorId,"));
        assert!(mapper_rs.contains("isbn: Set(self.isbn),"));
        assert!(mapper_rs.contains("author_id: Set(self.author.into_id()),"));
        assert!(mapper_rs.contains("published_at: Set(self.published_at),"));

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
            db_backend: DbBackendKind::Sqlite,
            columns: vec![EntityColumn {
                name: "rating".to_owned(),
                kind: EntityColumnKind::Integer,
                nullable: false,
                unique: false,
            }],
            relations: Vec::new(),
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

    #[test]
    fn add_entity_changes_drops_eq_for_float_and_deduplicates_related_impls() {
        let src = r#"//! SeaORM entity for the `items` table.

use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "items")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
"#;

        let cols = vec![
            EntityColumn {
                name: "sku".to_owned(),
                kind: EntityColumnKind::String { length: Some(64) },
                nullable: false,
                unique: true,
            },
            EntityColumn {
                name: "weight".to_owned(),
                kind: EntityColumnKind::Float,
                nullable: false,
                unique: false,
            },
            EntityColumn {
                name: "opens_at".to_owned(),
                kind: EntityColumnKind::Time,
                nullable: true,
                unique: false,
            },
        ];
        let rels = vec![SeaOrmRelationVariant::HasOne {
            variant: "Profile".to_owned(),
            target_entity_path: "crate::profile::entity::Entity".to_owned(),
        }];
        let related = vec![RelatedImplSpec::Direct {
            target_entity_path: "crate::profile::entity::Entity".to_owned(),
            relation_variant: "Profile".to_owned(),
        }];

        let (updated, changes) =
            add_entity_changes_to_source(src, &cols, &rels, &related, DbBackendKind::Postgres)
                .unwrap();
        syn::parse_file(&updated).unwrap();
        assert_ne!(changes, Vec::<String>::new());
        assert!(updated.contains("use chrono::NaiveTime;"));
        assert!(updated.contains("#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]"));
        assert!(!updated.contains("PartialEq, Eq, DeriveEntityModel"));
        assert!(updated.contains("#[sea_orm(column_type = \"String(StringLen::N(64))\", unique)]"));
        assert!(updated.contains("has_one = \"crate::profile::entity::Entity\""));
        assert!(updated.contains("impl Related<crate::profile::entity::Entity> for Entity"));

        let (again, changes_again) =
            add_entity_changes_to_source(&updated, &cols, &rels, &related, DbBackendKind::Postgres)
                .unwrap();
        assert_eq!(again, updated);
        assert_eq!(changes_again, Vec::<String>::new());
    }
}
