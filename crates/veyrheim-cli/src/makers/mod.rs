//! Code generation makers (`make:*`) for Veyrheim projects.

use std::path::Path;

use anyhow::{Result, bail};

use crate::makers::plan::FileEditPlan;
use crate::naming::{is_valid_rust_ident, to_snake_case};
use crate::project_index::ProjectIndex;
use crate::prompt::{Prompter, TextPrompt};
use crate::scaffold_resource::GeneratedFile;
use crate::wiring::WireItem;

pub mod authenticator;
pub mod dto;
pub mod entity;
pub mod field_wizard;
pub mod filter;
pub mod hook;
pub mod mapper;
pub mod plan;
pub mod processor;
pub mod provider;
pub mod seeder;
pub mod test_gen;
pub mod updater;
pub mod voter;

/// Resolves a `snake_case` migration name interactively when omitted on the CLI.
///
/// # Errors
///
/// Returns an error if no name is supplied in non-interactive mode or the entered name is not
/// a valid `snake_case` identifier.
pub fn resolve_migration_name_interactive(
    prompter: &mut dyn Prompter,
    index: &ProjectIndex,
    name: Option<String>,
) -> Result<String> {
    let raw = if let Some(n) = name {
        n
    } else {
        let suggestions: Vec<String> = index
            .table_names()
            .into_iter()
            .map(|table| format!("create_{table}"))
            .collect();
        let validator = |value: &str| {
            let snake = to_snake_case(value.trim());
            if snake.is_empty() || !is_valid_rust_ident(&snake) {
                Err("migration name must be a non-empty snake_case identifier (e.g. `create_books`)".to_owned())
            } else {
                Ok(())
            }
        };
        prompter.text_with_options(
            TextPrompt::new("Migration name (snake_case)")
                .placeholder("e.g. create_books")
                .suggestions(&suggestions)
                .validator(&validator),
        )?
    };

    let snake = to_snake_case(raw.trim());
    if snake.is_empty() || !is_valid_rust_ident(&snake) {
        bail!(
            "invalid migration name `{raw}` (expected snake_case identifier like `create_books`)"
        );
    }
    Ok(snake)
}

/// Builds a [`FileEditPlan`] from rendered [`GeneratedFile`]s, optional `src/lib.rs` wiring,
/// and follow-up next steps.
///
/// # Errors
///
/// Returns an error if `lib.rs` exists for wiring but cannot be read.
pub fn plan_from_generated(
    title: impl Into<String>,
    base_dir: &Path,
    files: &[GeneratedFile],
    wire: Option<(&Path, &WireItem, bool)>,
    next_steps: &[String],
) -> Result<FileEditPlan> {
    let mut plan = FileEditPlan::new(title);
    plan.add_generated_files(base_dir, files);
    if let Some((src_dir, item, no_wire)) = wire {
        let hints = plan.add_wire_item(src_dir, item, no_wire)?;
        for hint in hints {
            plan.add_next_step(hint);
        }
    }
    for step in next_steps {
        plan.add_next_step(step.clone());
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::path::PathBuf;

    use crate::prompt::{IoPrompter, NonInteractivePrompter};

    use super::*;

    #[test]
    fn resolves_migration_name_interactively_and_validates() {
        let index = ProjectIndex::default();
        let mut out = Vec::new();
        let mut prompter = IoPrompter::new(Cursor::new("123bad\nCreateBooks\n"), &mut out, true);
        let name = resolve_migration_name_interactive(&mut prompter, &index, None).unwrap();
        assert_eq!(name, "create_books");

        let mut non_int = NonInteractivePrompter;
        assert!(resolve_migration_name_interactive(&mut non_int, &index, None).is_err());
        assert_eq!(
            resolve_migration_name_interactive(&mut non_int, &index, Some("add_isbn".to_owned()),)
                .unwrap(),
            "add_isbn"
        );
    }

    fn rich_index() -> ProjectIndex {
        use crate::project_index::{IndexedEntity, IndexedField, IndexedResource};

        ProjectIndex {
            project_root: Some(PathBuf::from(".")),
            package_name: Some("bookstore".to_owned()),
            has_orm: true,
            db_backend: None,
            resources: vec![IndexedResource {
                short_name: "Book".to_owned(),
                struct_name: "Book".to_owned(),
                module_name: "book".to_owned(),
                file_path: PathBuf::from("src/book/mod.rs"),
                base_path: "/api/books".to_owned(),
                id_type: "Uuid".to_owned(),
                fields: vec![
                    IndexedField {
                        name: "id".to_owned(),
                        rust_type: "Uuid".to_owned(),
                        is_identifier: true,
                        is_nullable: false,
                    },
                    IndexedField {
                        name: "title".to_owned(),
                        rust_type: "String".to_owned(),
                        is_identifier: false,
                        is_nullable: false,
                    },
                ],
                operations: vec!["get".to_owned(), "post".to_owned()],
                has_entity: true,
                has_mapper: true,
                has_provider_dir: true,
                has_processor_dir: true,
            }],
            entities: vec![IndexedEntity {
                name: "Book".to_owned(),
                table_name: "books".to_owned(),
                file_path: PathBuf::from("src/book/entity/mod.rs"),
                columns: Vec::new(),
                relations: Vec::new(),
            }],
            route_paths: vec!["/api/books".to_owned()],
            state_types: vec!["DatabaseConnection".to_owned()],
            security_attributes: vec!["ROLE_ADMIN".to_owned(), "ROLE_USER".to_owned()],
            migrations: Vec::new(),
        }
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn interactive_resolvers_for_all_makers_use_project_index() {
        let index = rich_index();
        let theme = crate::theme::Theme::plain();

        // mapper: picks Book, declines adding extra fields -> auto-imports `title`
        let mut out = Vec::new();
        let mut p = IoPrompter::new(Cursor::new("Book\nn\n"), &mut out, true);
        let mapper = mapper::resolve_mapper_interactive(
            &mut p,
            &index,
            theme,
            None,
            PathBuf::from("src"),
            None,
            false,
        )
        .unwrap();
        assert_eq!(mapper.name, "Book");
        assert_eq!(mapper.fields.len(), 1);
        assert_eq!(mapper.fields[0].name, "title");

        // provider: Book, subresource (3), uri_var author_id
        let mut out = Vec::new();
        let mut p = IoPrompter::new(Cursor::new("Book\n3\nauthor_id\n"), &mut out, true);
        let provider = provider::resolve_provider_wizard(
            &mut p,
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
        .unwrap();
        assert_eq!(provider.kind, provider::ProviderKind::Subresource);
        assert_eq!(provider.uri_var.as_deref(), Some("author_id"));
        assert_eq!(provider.state_type, "DatabaseConnection");

        // processor: Book, custom (4), DiscountInput, DiscountOutput
        let mut out = Vec::new();
        let mut p = IoPrompter::new(
            Cursor::new("Book\n4\nDiscountInput\nDiscountOutput\n"),
            &mut out,
            true,
        );
        let processor = processor::resolve_processor_wizard(
            &mut p,
            &index,
            None,
            None,
            None,
            None,
            None,
            PathBuf::from("src"),
            None,
            None,
            false,
        )
        .unwrap();
        assert_eq!(processor.kind, processor::ProcessorKind::Custom);
        assert_eq!(processor.input_dto.as_deref(), Some("DiscountInput"));
        assert_eq!(processor.output_dto.as_deref(), Some("DiscountOutput"));

        // dto: Discount, resource Book, kind input (2), field percent: u32 (not nullable), stop
        let mut out = Vec::new();
        let mut p = IoPrompter::new(
            Cursor::new("Discount\nBook\n2\npercent\nu32\nn\n\n"),
            &mut out,
            true,
        );
        let dto = dto::resolve_dto_interactive(
            &mut p,
            &index,
            theme,
            None,
            None,
            None,
            None,
            PathBuf::from("src"),
            false,
        )
        .unwrap();
        assert_eq!(dto.kind, dto::DtoKind::Input);
        assert_eq!(dto.resource.as_deref(), Some("Book"));
        assert_eq!(dto.fields.len(), 1);
        assert_eq!(dto.fields[0].rust_type, "u32");

        // voter: BookOwnerVoter, resource Book, default attr -> BOOK_EDIT
        let mut out = Vec::new();
        let mut p = IoPrompter::new(Cursor::new("BookOwnerVoter\nBook\n\n"), &mut out, true);
        let voter = voter::resolve_voter_interactive(
            &mut p,
            &index,
            None,
            None,
            None,
            PathBuf::from("src"),
            false,
            false,
        )
        .unwrap();
        assert_eq!(voter.attribute, "BOOK_EDIT");

        // authenticator: ApiKeyAuth, kind api-key (2)
        let mut out = Vec::new();
        let mut p = IoPrompter::new(Cursor::new("ApiKeyAuth\n2\n"), &mut out, true);
        let auth = authenticator::resolve_authenticator_wizard(
            &mut p,
            None,
            None,
            PathBuf::from("src"),
            false,
            false,
        )
        .unwrap();
        assert_eq!(auth.kind, authenticator::AuthenticatorKind::ApiKey);

        // hook: AuditHook
        let mut out = Vec::new();
        let mut p = IoPrompter::new(Cursor::new("AuditHook\n"), &mut out, true);
        let hook = hook::resolve_hook_interactive(&mut p, None, PathBuf::from("src"), false, false)
            .unwrap();
        assert_eq!(hook.name, "AuditHook");

        // filter: RecentBooksFilter -> default param recent_books, type u32
        let mut out = Vec::new();
        let mut p = IoPrompter::new(Cursor::new("RecentBooksFilter\n\nu32\n"), &mut out, true);
        let filter = filter::resolve_filter_interactive(
            &mut p,
            None,
            None,
            None,
            PathBuf::from("src"),
            false,
        )
        .unwrap();
        assert_eq!(filter.param, "recent_books");
        assert_eq!(filter.value_type, "u32");

        // test_gen: Book -> auto-fills /api/books, bookstore
        let mut out = Vec::new();
        let mut p = IoPrompter::new(Cursor::new("Book\n"), &mut out, true);
        let test_opts = test_gen::resolve_test_interactive(
            &mut p,
            &index,
            None,
            None,
            None,
            PathBuf::from("tests"),
            false,
        )
        .unwrap();
        assert_eq!(test_opts.path.as_deref(), Some("/api/books"));
        assert_eq!(test_opts.crate_name, "bookstore");

        // seeder: Book, format both (3) -> auto-fills table `books`
        let mut out = Vec::new();
        let mut p = IoPrompter::new(Cursor::new("Book\n3\n"), &mut out, true);
        let seeder = seeder::resolve_seeder_interactive(
            &mut p,
            &index,
            None,
            false,
            false,
            None,
            PathBuf::from("."),
            false,
        )
        .unwrap();
        assert_eq!(seeder.format, seeder::SeederFormat::Both);
        assert_eq!(seeder.table.as_deref(), Some("books"));
    }
}
