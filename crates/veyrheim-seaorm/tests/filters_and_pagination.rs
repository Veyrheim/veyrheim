//! SQLite in-memory tests for `apply_filters`, `apply_order`, partial & cursor pagination,
//! `ensure_iri_exists`, and `find_by_uri_variables`.

use chrono::{TimeZone, Utc};
use rust_decimal::Decimal;
use sea_orm::ActiveValue::Set;
use sea_orm::entity::prelude::*;
use sea_orm::{ConnectionTrait, Database, Schema};
use uuid::Uuid;
use veyrheim_core::{
    DateFilter, DateNullManagement, FilterCondition, FilterScalar, OrderSpec, PageMode,
    PaginationInput, RangeFilter, ResourceFilters, SearchFilter, SearchStrategy, SingleId,
    SortDirection,
};
use veyrheim_seaorm::{SeaOrmQueryExt, find_by_uri_variables, paginate, paginate_cursor};

mod product_entity {
    use chrono::{DateTime, Utc};
    use rust_decimal::Decimal;
    use sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "products")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub id: Uuid,
        pub name: String,
        pub price: Decimal,
        pub rating: i32,
        pub in_stock: bool,
        pub notes: Option<String>,
        pub released_at: Option<DateTime<Utc>>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ProductFilterable {
    Name,
    Price,
    Rating,
    InStock,
    Notes,
    ReleasedAt,
}

#[derive(Debug, Default, Clone)]
struct ProductFilters {
    entries: Vec<(ProductFilterable, FilterCondition)>,
}

impl ResourceFilters for ProductFilters {
    type Filterable = ProductFilterable;

    fn parse_query(_: &veyrheim_core::QueryParams) -> Result<Self, veyrheim_core::ApiError> {
        Ok(Self::default())
    }

    fn parse_order(
        _: &veyrheim_core::QueryParams,
    ) -> Result<OrderSpec<Self::Filterable>, veyrheim_core::ApiError> {
        Ok(OrderSpec::default())
    }

    fn entries(&self) -> Vec<(Self::Filterable, FilterCondition)> {
        self.entries.clone()
    }
}

fn product_column(p: ProductFilterable) -> product_entity::Column {
    match p {
        ProductFilterable::Name => product_entity::Column::Name,
        ProductFilterable::Price => product_entity::Column::Price,
        ProductFilterable::Rating => product_entity::Column::Rating,
        ProductFilterable::InStock => product_entity::Column::InStock,
        ProductFilterable::Notes => product_entity::Column::Notes,
        ProductFilterable::ReleasedAt => product_entity::Column::ReleasedAt,
    }
}

async fn setup_seeded_db() -> (DatabaseConnection, Vec<Uuid>) {
    let db = Database::connect("sqlite::memory:")
        .await
        .expect("connect sqlite");
    let schema = Schema::new(db.get_database_backend());
    db.execute(&schema.create_table_from_entity(product_entity::Entity))
        .await
        .expect("create table");

    let dt_2020 = Utc.with_ymd_and_hms(2020, 6, 1, 0, 0, 0).unwrap();
    let dt_2024 = Utc.with_ymd_and_hms(2024, 6, 1, 0, 0, 0).unwrap();

    let rows = [
        (
            "Dune Chronicles",
            Decimal::new(2000, 2),
            5,
            true,
            Some("Classic"),
            Some(dt_2020),
        ),
        (
            "Foundation Edge",
            Decimal::new(1500, 2),
            4,
            true,
            None,
            Some(dt_2024),
        ),
        (
            "Hyperion Cantos",
            Decimal::new(3000, 2),
            5,
            false,
            Some("Epic"),
            None,
        ),
        (
            "The Dune Messiah",
            Decimal::new(1200, 2),
            3,
            true,
            Some("Sequel"),
            Some(dt_2024),
        ),
    ];

    let mut ids = Vec::new();
    for (name, price, rating, in_stock, notes, released_at) in rows {
        let id = Uuid::now_v7();
        ids.push(id);
        product_entity::ActiveModel {
            id: Set(id),
            name: Set(name.to_owned()),
            price: Set(price),
            rating: Set(rating),
            in_stock: Set(in_stock),
            notes: Set(notes.map(str::to_owned)),
            released_at: Set(released_at),
        }
        .insert(&db)
        .await
        .expect("insert");
    }

    (db, ids)
}

#[tokio::test]
async fn apply_filters_and_order_cover_all_filter_types_against_sqlite() {
    let (db, ids) = setup_seeded_db().await;

    // 1. WordStart case-insensitive + Boolean + Exists + Order
    let filters = ProductFilters {
        entries: vec![
            (
                ProductFilterable::Name,
                FilterCondition::Search(SearchFilter {
                    strategy: SearchStrategy::WordStart,
                    case_insensitive: true,
                    values: vec!["dune".to_owned()],
                }),
            ),
            (ProductFilterable::InStock, FilterCondition::Boolean(true)),
            (ProductFilterable::Notes, FilterCondition::Exists(true)),
        ],
    };
    let order = OrderSpec::new(vec![(ProductFilterable::Price, SortDirection::Asc)]);

    let q = product_entity::Entity::find()
        .apply_filters(&filters, product_column)
        .apply_order(&order, product_column);
    let page = paginate(q, &PaginationInput::new(1, 10).unwrap(), &db, |m| m.name)
        .await
        .expect("paginate");
    assert_eq!(page.items, vec!["The Dune Messiah", "Dune Chronicles"]);

    // 2. Range + Numeric
    let filters = ProductFilters {
        entries: vec![
            (
                ProductFilterable::Price,
                FilterCondition::Range(RangeFilter {
                    gt: None,
                    gte: Some(FilterScalar::Decimal(Decimal::new(1500, 2))),
                    lt: None,
                    lte: Some(FilterScalar::Decimal(Decimal::new(3000, 2))),
                    between: None,
                }),
            ),
            (
                ProductFilterable::Rating,
                FilterCondition::Numeric(vec![FilterScalar::Int(5)]),
            ),
        ],
    };
    let q = product_entity::Entity::find()
        .apply_filters(&filters, product_column)
        .apply_order(
            &OrderSpec::new(vec![(ProductFilterable::Name, SortDirection::Asc)]),
            product_column,
        );
    let page = paginate(q, &PaginationInput::new(1, 10).unwrap(), &db, |m| m.name)
        .await
        .expect("range+numeric");
    assert_eq!(page.items, vec!["Dune Chronicles", "Hyperion Cantos"]);

    // 3. Date filter with IncludeNullBefore matches 2020 row AND NULL row
    let cutoff = Utc.with_ymd_and_hms(2022, 1, 1, 0, 0, 0).unwrap();
    let filters = ProductFilters {
        entries: vec![(
            ProductFilterable::ReleasedAt,
            FilterCondition::Date(DateFilter {
                before: Some(cutoff),
                strictly_before: None,
                after: None,
                strictly_after: None,
                null_management: DateNullManagement::IncludeNullBefore,
            }),
        )],
    };
    let q = product_entity::Entity::find()
        .apply_filters(&filters, product_column)
        .apply_order(
            &OrderSpec::new(vec![(ProductFilterable::Name, SortDirection::Asc)]),
            product_column,
        );
    let page = paginate(q, &PaginationInput::new(1, 10).unwrap(), &db, |m| m.name)
        .await
        .expect("date");
    assert_eq!(page.items, vec!["Dune Chronicles", "Hyperion Cantos"]);

    // 4. find_by_uri_variables
    let found = find_by_uri_variables::<product_entity::Entity, _, _>(&SingleId::new(ids[0]), &db)
        .await
        .expect("lookup")
        .expect("exists");
    assert_eq!(found.name, "Dune Chronicles");
}

#[tokio::test]
async fn partial_and_cursor_pagination_against_sqlite_uuid_v7() {
    let (db, _) = setup_seeded_db().await;

    // Partial pagination (no count, has_next = true)
    let partial_input = PaginationInput::new(1, 2).unwrap().with_partial(true);
    let p1 = paginate(product_entity::Entity::find(), &partial_input, &db, |m| {
        m.name
    })
    .await
    .expect("partial");
    assert_eq!(p1.total_items(), None);
    assert_eq!(
        p1.mode,
        PageMode::Partial {
            page: 1,
            items_per_page: 2,
            has_next: true
        }
    );
    assert_eq!(p1.items.len(), 2);

    // Cursor pagination walks all 4 rows in 2 pages of 2 using UUID v7 cursor
    let c1 = paginate_cursor(
        product_entity::Entity::find(),
        product_entity::Column::Id,
        &PaginationInput::new(1, 2).unwrap(),
        &db,
        |m| m.id,
        |m| m.name,
    )
    .await
    .expect("cursor page 1");
    assert_eq!(c1.items, vec!["Dune Chronicles", "Foundation Edge"]);
    let PageMode::Cursor {
        next_cursor: Some(next_tok),
        prev_cursor: None,
        ..
    } = c1.mode
    else {
        panic!("expected next cursor on page 1");
    };

    let c2 = paginate_cursor(
        product_entity::Entity::find(),
        product_entity::Column::Id,
        &PaginationInput::new(1, 2)
            .unwrap()
            .with_cursor(Some(next_tok)),
        &db,
        |m| m.id,
        |m| m.name,
    )
    .await
    .expect("cursor page 2");
    assert_eq!(c2.items, vec!["Hyperion Cantos", "The Dune Messiah"]);
    let PageMode::Cursor {
        next_cursor: None,
        prev_cursor: Some(_),
        ..
    } = c2.mode
    else {
        panic!("expected end of cursor pagination on page 2");
    };
}
