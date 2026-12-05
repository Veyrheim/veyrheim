//! SQLite in-memory tests for `veyrheim-seaorm` pagination helper.

use sea_orm::entity::prelude::*;
use sea_orm::{ActiveValue::Set, ConnectionTrait, Database, QueryOrder, Schema};
use veyrheim_core::PaginationInput;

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

#[tokio::test]
async fn paginate_returns_expected_pages_and_totals_against_sqlite_memory() {
    let db = Database::connect("sqlite::memory:")
        .await
        .expect("connect sqlite");
    let backend = db.get_database_backend();
    let schema = Schema::new(backend);
    let stmt = schema.create_table_from_entity(item_entity::Entity);
    db.execute(&stmt).await.expect("create table");

    for label in ["Alpha", "Beta", "Gamma", "Delta", "Epsilon"] {
        item_entity::ActiveModel {
            name: Set(label.to_owned()),
            ..Default::default()
        }
        .insert(&db)
        .await
        .expect("insert");
    }

    let query = item_entity::Entity::find().order_by_asc(item_entity::Column::Id);
    let page2 = veyrheim_seaorm::paginate(
        query,
        &PaginationInput::new(2, 2).expect("valid"),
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
}
