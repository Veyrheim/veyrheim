//! Cross-database integration tests for `apply_filters`, `apply_order`, partial & cursor
//! pagination, `ensure_iri_exists`, and `find_by_uri_variables` across SQLite (file-backed),
//! PostgreSQL, and MySQL.

#![cfg(feature = "orm")]

mod common;

use chrono::{TimeZone, Utc};
use rust_decimal::Decimal;
use sea_orm::ActiveValue::Set;
use sea_orm::entity::prelude::*;
use sea_orm::{ConnectionTrait, Schema};
use uuid::Uuid;
use veyrheim::core::{
    ApiError, ApiResource, DateFilter, DateNullManagement, FilterCondition, FilterScalar, Iri,
    OrderSpec, PageMode, PaginationConfig, PaginationInput, RangeFilter, ResourceFilters,
    ResourceMetadata, SearchFilter, SearchStrategy, SingleId, SortDirection, StatusCode,
    ValidateResource,
};
use veyrheim::orm::{
    OrmQueryExt, ensure_iri_exists, find_by_uri_variables, paginate, paginate_cursor,
};

use common::{TestBackend, run_with_isolated_db};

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
        #[sea_orm(column_type = "Decimal(Some((19, 4)))")]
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
    Id,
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

    fn parse_query(_: &veyrheim::core::QueryParams) -> Result<Self, ApiError> {
        Ok(Self::default())
    }

    fn parse_order(
        _: &veyrheim::core::QueryParams,
    ) -> Result<OrderSpec<Self::Filterable>, ApiError> {
        Ok(OrderSpec::default())
    }

    fn entries(&self) -> Vec<(Self::Filterable, FilterCondition)> {
        self.entries.clone()
    }
}

#[derive(Debug, Clone)]
struct ProductResource {
    id: Uuid,
}

impl ValidateResource for ProductResource {}

const PRODUCT_METADATA: ResourceMetadata = ResourceMetadata {
    short_name: "Product",
    rust_type_name: "ProductResource",
    base_path: "/products",
    jsonld_types: &["Product"],
    description: None,
    tag: None,
    properties: &[],
    operations: &[],
    pagination: PaginationConfig::DEFAULT,
    filters: &[],
    default_order: &[],
    property_filter_enabled: false,
    max_depth: None,
    security: None,
    cache_headers: None,
};

impl ApiResource for ProductResource {
    type Id = Uuid;
    type UriVariables = SingleId<Uuid>;
    type Filterable = ProductFilterable;
    type Filters = ProductFilters;
    type ReadDto = ();
    type WriteDto = ();
    type PatchDto = ();

    const METADATA: &'static ResourceMetadata = &PRODUCT_METADATA;

    fn id(&self) -> &Self::Id {
        &self.id
    }

    fn to_read_dto(&self) -> Self::ReadDto {}

    fn from_write_dto((): Self::WriteDto) -> Result<Self, ApiError> {
        Ok(Self { id: Uuid::now_v7() })
    }

    fn apply_write_dto(&mut self, (): Self::WriteDto) -> Result<(), ApiError> {
        Ok(())
    }

    fn apply_patch_dto(&mut self, (): Self::PatchDto) -> Result<(), ApiError> {
        Ok(())
    }
}

fn product_column(p: ProductFilterable) -> product_entity::Column {
    match p {
        ProductFilterable::Id => product_entity::Column::Id,
        ProductFilterable::Name => product_entity::Column::Name,
        ProductFilterable::Price => product_entity::Column::Price,
        ProductFilterable::Rating => product_entity::Column::Rating,
        ProductFilterable::InStock => product_entity::Column::InStock,
        ProductFilterable::Notes => product_entity::Column::Notes,
        ProductFilterable::ReleasedAt => product_entity::Column::ReleasedAt,
    }
}

async fn seed_products(db: &DatabaseConnection) -> Vec<Uuid> {
    let schema = Schema::new(db.get_database_backend());
    db.execute(&schema.create_table_from_entity(product_entity::Entity))
        .await
        .expect("create products table");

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
        .insert(db)
        .await
        .expect("insert product");
    }

    ids
}

#[allow(clippy::too_many_lines)]
async fn assert_search_filters(db: &DatabaseConnection) {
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
    let page = paginate(q, &PaginationInput::new(1, 10).unwrap(), db, |m| m.name)
        .await
        .expect("paginate word_start");
    assert_eq!(page.items, vec!["The Dune Messiah", "Dune Chronicles"]);

    for (strategy, needle, expected) in [
        (SearchStrategy::Partial, "oundat", "Foundation Edge"),
        (SearchStrategy::Start, "hyper", "Hyperion Cantos"),
        (SearchStrategy::End, "messiah", "The Dune Messiah"),
    ] {
        let strategy_filters = ProductFilters {
            entries: vec![(
                ProductFilterable::Name,
                FilterCondition::Search(SearchFilter {
                    strategy,
                    case_insensitive: true,
                    values: vec![needle.to_owned()],
                }),
            )],
        };
        let q = product_entity::Entity::find().apply_filters(&strategy_filters, product_column);
        let page = paginate(q, &PaginationInput::new(1, 10).unwrap(), db, |m| m.name)
            .await
            .expect("search strategy");
        assert_eq!(page.items, vec![expected]);
    }

    product_entity::ActiveModel {
        id: Set(Uuid::now_v7()),
        name: Set("100% Pure_Rust! Guide".to_owned()),
        price: Set(Decimal::new(999, 2)),
        rating: Set(2),
        in_stock: Set(true),
        notes: Set(Some("Special chars".to_owned())),
        released_at: Set(Some(Utc.with_ymd_and_hms(2025, 1, 1, 0, 0, 0).unwrap())),
    }
    .insert(db)
    .await
    .expect("insert wildcard product");

    for literal in ["100%", "pure_rust!", "_rust"] {
        let wildcard_filters = ProductFilters {
            entries: vec![(
                ProductFilterable::Name,
                FilterCondition::Search(SearchFilter {
                    strategy: SearchStrategy::Partial,
                    case_insensitive: true,
                    values: vec![literal.to_owned()],
                }),
            )],
        };
        let q = product_entity::Entity::find().apply_filters(&wildcard_filters, product_column);
        let page = paginate(q, &PaginationInput::new(1, 10).unwrap(), db, |m| m.name)
            .await
            .expect("escaped wildcard search");
        assert_eq!(
            page.items,
            vec!["100% Pure_Rust! Guide"],
            "literal `{literal}` must not act as a SQL LIKE wildcard"
        );
    }

    let bogus_wildcard = ProductFilters {
        entries: vec![(
            ProductFilterable::Name,
            FilterCondition::Search(SearchFilter {
                strategy: SearchStrategy::Partial,
                case_insensitive: true,
                values: vec!["Dune%Chronicles".to_owned()],
            }),
        )],
    };
    let q = product_entity::Entity::find().apply_filters(&bogus_wildcard, product_column);
    let page = paginate(q, &PaginationInput::new(1, 10).unwrap(), db, |m| m.name)
        .await
        .expect("non-matching escaped wildcard search");
    assert_eq!(page.items, Vec::<String>::new());

    let exact_cs = ProductFilters {
        entries: vec![(
            ProductFilterable::Name,
            FilterCondition::Search(SearchFilter {
                strategy: SearchStrategy::Exact,
                case_insensitive: false,
                values: vec!["Dune Chronicles".to_owned()],
            }),
        )],
    };
    let page = paginate(
        product_entity::Entity::find().apply_filters(&exact_cs, product_column),
        &PaginationInput::new(1, 10).unwrap(),
        db,
        |m| m.name,
    )
    .await
    .expect("exact case-sensitive search");
    assert_eq!(page.items, vec!["Dune Chronicles"]);

    let empty_search = ProductFilters {
        entries: vec![(
            ProductFilterable::Name,
            FilterCondition::Search(SearchFilter {
                strategy: SearchStrategy::Partial,
                case_insensitive: true,
                values: vec![],
            }),
        )],
    };
    let page = paginate(
        product_entity::Entity::find().apply_filters(&empty_search, product_column),
        &PaginationInput::new(1, 10).unwrap(),
        db,
        |m| m.name,
    )
    .await
    .expect("empty search");
    assert_eq!(page.items.len(), 5);

    let exists_false = ProductFilters {
        entries: vec![(ProductFilterable::Notes, FilterCondition::Exists(false))],
    };
    let page = paginate(
        product_entity::Entity::find()
            .apply_filters(&exists_false, product_column)
            .apply_order(
                &OrderSpec::new(vec![(ProductFilterable::Name, SortDirection::Desc)]),
                product_column,
            ),
        &PaginationInput::new(1, 10).unwrap(),
        db,
        |m| m.name,
    )
    .await
    .expect("exists false");
    assert_eq!(page.items, vec!["Foundation Edge"]);
}

#[allow(clippy::too_many_lines)]
async fn assert_range_numeric_and_date_filters(db: &DatabaseConnection) {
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
    let page = paginate(q, &PaginationInput::new(1, 10).unwrap(), db, |m| m.name)
        .await
        .expect("range+numeric");
    assert_eq!(page.items, vec!["Dune Chronicles", "Hyperion Cantos"]);

    let fractional_filters = ProductFilters {
        entries: vec![(
            ProductFilterable::Price,
            FilterCondition::Range(RangeFilter {
                gt: Some(FilterScalar::Decimal(Decimal::new(990, 2))),
                gte: None,
                lt: Some(FilterScalar::Decimal(Decimal::new(1000, 2))),
                lte: None,
                between: None,
            }),
        )],
    };
    let q = product_entity::Entity::find().apply_filters(&fractional_filters, product_column);
    let page = paginate(q, &PaginationInput::new(1, 10).unwrap(), db, |m| m.price)
        .await
        .expect("fractional decimal range");
    assert_eq!(page.items, vec![Decimal::new(999, 2)]);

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
    let page = paginate(q, &PaginationInput::new(1, 10).unwrap(), db, |m| m.name)
        .await
        .expect("date");
    assert_eq!(page.items, vec!["Dune Chronicles", "Hyperion Cantos"]);

    let between_filters = ProductFilters {
        entries: vec![(
            ProductFilterable::Rating,
            FilterCondition::Range(RangeFilter {
                gt: None,
                gte: None,
                lt: None,
                lte: None,
                between: Some((FilterScalar::Float(3.0), FilterScalar::Float(4.0))),
            }),
        )],
    };
    let page = paginate(
        product_entity::Entity::find()
            .apply_filters(&between_filters, product_column)
            .apply_order(
                &OrderSpec::new(vec![(ProductFilterable::Rating, SortDirection::Desc)]),
                product_column,
            ),
        &PaginationInput::new(1, 10).unwrap(),
        db,
        |m| m.name,
    )
    .await
    .expect("between float range");
    assert_eq!(page.items, vec!["Foundation Edge", "The Dune Messiah"]);

    let exact_str = ProductFilters {
        entries: vec![
            (
                ProductFilterable::Name,
                FilterCondition::ExactScalars(vec![FilterScalar::String(
                    "Foundation Edge".to_owned(),
                )]),
            ),
            (
                ProductFilterable::Rating,
                FilterCondition::ExactScalars(vec![]),
            ),
        ],
    };
    let page = paginate(
        product_entity::Entity::find().apply_filters(&exact_str, product_column),
        &PaginationInput::new(1, 10).unwrap(),
        db,
        |m| m.id,
    )
    .await
    .expect("exact string + empty scalars");
    assert_eq!(page.items.len(), 1);
    let foundation_id = page.items[0];

    let exact_uuid = ProductFilters {
        entries: vec![(
            ProductFilterable::Id,
            FilterCondition::ExactScalars(vec![FilterScalar::Uuid(foundation_id)]),
        )],
    };
    let page = paginate(
        product_entity::Entity::find().apply_filters(&exact_uuid, product_column),
        &PaginationInput::new(1, 10).unwrap(),
        db,
        |m| m.name,
    )
    .await
    .expect("exact uuid scalar");
    assert_eq!(page.items, vec!["Foundation Edge"]);

    let dt_2024 = Utc.with_ymd_and_hms(2024, 6, 1, 0, 0, 0).unwrap();
    let strictly_before_excl = ProductFilters {
        entries: vec![(
            ProductFilterable::ReleasedAt,
            FilterCondition::Date(DateFilter {
                before: None,
                strictly_before: Some(dt_2024),
                after: None,
                strictly_after: None,
                null_management: DateNullManagement::ExcludeNull,
            }),
        )],
    };
    let page = paginate(
        product_entity::Entity::find().apply_filters(&strictly_before_excl, product_column),
        &PaginationInput::new(1, 10).unwrap(),
        db,
        |m| m.name,
    )
    .await
    .expect("strictly_before ExcludeNull");
    assert_eq!(page.items, vec!["Dune Chronicles"]);

    let after_incl_null = ProductFilters {
        entries: vec![(
            ProductFilterable::ReleasedAt,
            FilterCondition::Date(DateFilter {
                before: None,
                strictly_before: None,
                after: Some(dt_2024),
                strictly_after: None,
                null_management: DateNullManagement::IncludeNullAfter,
            }),
        )],
    };
    let page = paginate(
        product_entity::Entity::find()
            .apply_filters(&after_incl_null, product_column)
            .apply_order(
                &OrderSpec::new(vec![(ProductFilterable::Name, SortDirection::Asc)]),
                product_column,
            ),
        &PaginationInput::new(1, 10).unwrap(),
        db,
        |m| m.name,
    )
    .await
    .expect("after IncludeNullAfter");
    assert_eq!(
        page.items,
        vec![
            "100% Pure_Rust! Guide",
            "Foundation Edge",
            "Hyperion Cantos",
            "The Dune Messiah",
        ]
    );

    let strictly_after_excl = ProductFilters {
        entries: vec![(
            ProductFilterable::ReleasedAt,
            FilterCondition::Date(DateFilter {
                before: None,
                strictly_before: None,
                after: None,
                strictly_after: Some(dt_2024),
                null_management: DateNullManagement::ExcludeNull,
            }),
        )],
    };
    let page = paginate(
        product_entity::Entity::find().apply_filters(&strictly_after_excl, product_column),
        &PaginationInput::new(1, 10).unwrap(),
        db,
        |m| m.name,
    )
    .await
    .expect("strictly_after ExcludeNull");
    assert_eq!(page.items, vec!["100% Pure_Rust! Guide"]);
}

async fn assert_relation_helpers(db: &DatabaseConnection, first_id: Uuid) {
    let found = find_by_uri_variables::<product_entity::Entity, _, _>(&SingleId::new(first_id), db)
        .await
        .expect("lookup")
        .expect("exists");
    assert_eq!(found.name, "Dune Chronicles");

    let hit_iri = Iri::<ProductResource>::from_id(first_id);
    let hit_model =
        ensure_iri_exists::<product_entity::Entity, ProductResource, _>(&hit_iri, db, "product")
            .await
            .expect("existing iri");
    assert_eq!(hit_model.name, "Dune Chronicles");

    let missing_iri = Iri::<ProductResource>::from_id(Uuid::now_v7());
    let miss_err = ensure_iri_exists::<product_entity::Entity, ProductResource, _>(
        &missing_iri,
        db,
        "product",
    )
    .await
    .expect_err("missing iri should return 422");
    assert_eq!(miss_err.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

async fn assert_filters_order_and_relations(backend: TestBackend) {
    run_with_isolated_db(backend, |db| async move {
        let ids = seed_products(&db).await;
        assert_search_filters(&db).await;
        assert_range_numeric_and_date_filters(&db).await;
        assert_relation_helpers(&db, ids[0]).await;
    })
    .await;
}

async fn assert_partial_and_cursor_pagination(backend: TestBackend) {
    run_with_isolated_db(backend, |db| async move {
        let _ids = seed_products(&db).await;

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

        let bad_cursor_err = paginate_cursor(
            product_entity::Entity::find(),
            product_entity::Column::Id,
            &PaginationInput::new(1, 2)
                .unwrap()
                .with_cursor(Some("not-a-valid-uuid".to_owned())),
            &db,
            |m| m.id,
            |m| m.name,
        )
        .await
        .expect_err("malformed cursor must return 400");
        assert_eq!(bad_cursor_err.status(), StatusCode::BAD_REQUEST);
    })
    .await;
}

#[tokio::test]
async fn apply_filters_order_and_relations_on_sqlite() {
    assert_filters_order_and_relations(TestBackend::Sqlite).await;
}

#[tokio::test]
#[ignore = "requires TEST_POSTGRES_URL"]
async fn apply_filters_order_and_relations_on_postgres() {
    assert_filters_order_and_relations(TestBackend::Postgres).await;
}

#[tokio::test]
#[ignore = "requires TEST_MYSQL_URL"]
async fn apply_filters_order_and_relations_on_mysql() {
    assert_filters_order_and_relations(TestBackend::Mysql).await;
}

#[tokio::test]
async fn partial_and_cursor_pagination_on_sqlite_uuid_v7() {
    assert_partial_and_cursor_pagination(TestBackend::Sqlite).await;
}

#[tokio::test]
#[ignore = "requires TEST_POSTGRES_URL"]
async fn partial_and_cursor_pagination_on_postgres_uuid_v7() {
    assert_partial_and_cursor_pagination(TestBackend::Postgres).await;
}

#[tokio::test]
#[ignore = "requires TEST_MYSQL_URL"]
async fn partial_and_cursor_pagination_on_mysql_uuid_v7() {
    assert_partial_and_cursor_pagination(TestBackend::Mysql).await;
}
