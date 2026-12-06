//! Cross-database integration tests for `veyrheim::orm::paginate` against SQLite (file-backed),
//! PostgreSQL, and MySQL.

#![cfg(feature = "orm")]

mod common;

use sea_orm::entity::prelude::*;
use sea_orm::{ActiveValue::Set, ConnectionTrait, QueryOrder, Schema};
use veyrheim::core::PaginationInput;

use common::{TestBackend, run_with_isolated_db};

mod item_entity {
    use sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "items")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub name: String,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

#[derive(Debug, PartialEq, Eq)]
struct ItemResource {
    id: i32,
    name: String,
}

async fn assert_numbered_pagination(backend: TestBackend) {
    run_with_isolated_db(backend, |db| async move {
        let schema = Schema::new(db.get_database_backend());
        let stmt = schema.create_table_from_entity(item_entity::Entity);
        db.execute(&stmt).await.expect("create items table");

        for label in ["Alpha", "Beta", "Gamma", "Delta", "Epsilon"] {
            item_entity::ActiveModel {
                name: Set(label.to_owned()),
                ..Default::default()
            }
            .insert(&db)
            .await
            .expect("insert item");
        }

        let query = item_entity::Entity::find().order_by_asc(item_entity::Column::Id);
        let page2 = veyrheim::orm::paginate(
            query,
            &PaginationInput::new(2, 2).expect("valid pagination"),
            &db,
            |m| ItemResource {
                id: m.id,
                name: m.name,
            },
        )
        .await
        .expect("paginate");

        assert_eq!(page2.total_items(), Some(5));
        assert_eq!(page2.last_page(), Some(3));
        assert_eq!(
            page2.items,
            vec![
                ItemResource {
                    id: 3,
                    name: "Gamma".to_owned(),
                },
                ItemResource {
                    id: 4,
                    name: "Delta".to_owned(),
                },
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn paginate_returns_expected_pages_and_totals_on_sqlite() {
    assert_numbered_pagination(TestBackend::Sqlite).await;
}

#[tokio::test]
#[ignore = "requires TEST_POSTGRES_URL"]
async fn paginate_returns_expected_pages_and_totals_on_postgres() {
    assert_numbered_pagination(TestBackend::Postgres).await;
}

#[tokio::test]
#[ignore = "requires TEST_MYSQL_URL"]
async fn paginate_returns_expected_pages_and_totals_on_mysql() {
    assert_numbered_pagination(TestBackend::Mysql).await;
}
