//! Exhaustive-match filter and ordering helpers (`apply_filters` / `apply_order`) for ORM
//! `Select<E>` queries.

use sea_orm::sea_query::{Expr, ExprTrait, Func, LikeExpr, SimpleExpr};
use sea_orm::{
    Condition, EntityTrait, IntoSimpleExpr, Order, QueryFilter, QueryOrder, Select, Value,
};
use veyrheim_core::{
    DateFilter, DateNullManagement, FilterCondition, FilterScalar, OrderSpec, RangeFilter,
    ResourceFilters, SearchFilter, SearchStrategy, SortDirection,
};

/// Extension trait adding [`apply_filters`](OrmQueryExt::apply_filters) and
/// [`apply_order`](OrmQueryExt::apply_order) to ORM [`Select<E>`] queries.
///
/// Providers pass a mapping function `Fn(R::Filterable) -> C` (for example returning
/// `entity::book::Column` or `SimpleExpr` for joined columns). Because `{Resource}Filterable` is a
/// generated enum, an exhaustive `match` guarantees compile-time column coverage whenever new
/// filters or sortable fields are added to a resource.
pub trait OrmQueryExt<E: EntityTrait>: Sized {
    /// Applies every active filter condition from `filters` onto this [`Select<E>`] query.
    #[must_use]
    fn apply_filters<F, C>(self, filters: &F, map_column: impl Fn(F::Filterable) -> C) -> Self
    where
        F: ResourceFilters,
        C: IntoSimpleExpr;

    /// Applies every sort directive in `order` onto this [`Select<E>`] query.
    #[must_use]
    fn apply_order<P, C>(self, order: &OrderSpec<P>, map_column: impl Fn(P) -> C) -> Self
    where
        P: Copy,
        C: IntoSimpleExpr;
}

impl<E: EntityTrait> OrmQueryExt<E> for Select<E> {
    fn apply_filters<F, C>(mut self, filters: &F, map_column: impl Fn(F::Filterable) -> C) -> Self
    where
        F: ResourceFilters,
        C: IntoSimpleExpr,
    {
        for (prop, condition) in filters.entries() {
            let expr = map_column(prop).into_simple_expr();
            self = apply_single_condition(self, expr, &condition);
        }
        self
    }

    fn apply_order<P, C>(mut self, order: &OrderSpec<P>, map_column: impl Fn(P) -> C) -> Self
    where
        P: Copy,
        C: IntoSimpleExpr,
    {
        for &(prop, dir) in order.entries() {
            let sea_dir = match dir {
                SortDirection::Asc => Order::Asc,
                SortDirection::Desc => Order::Desc,
            };
            self = self.order_by(map_column(prop), sea_dir);
        }
        self
    }
}

fn apply_single_condition<E: EntityTrait>(
    select: Select<E>,
    col: SimpleExpr,
    condition: &FilterCondition,
) -> Select<E> {
    match condition {
        FilterCondition::Search(search) => apply_search(select, &col, search),
        FilterCondition::ExactScalars(scalars) | FilterCondition::Numeric(scalars) => {
            apply_exact_scalars(select, &col, scalars)
        }
        FilterCondition::Range(range) => apply_range(select, &col, range),
        FilterCondition::Date(date) => apply_date(select, &col, date),
        FilterCondition::Boolean(val) => select.filter(col.eq(*val)),
        FilterCondition::Exists(true) => select.filter(col.is_not_null()),
        FilterCondition::Exists(false) => select.filter(col.is_null()),
    }
}

fn apply_search<E: EntityTrait>(
    select: Select<E>,
    col: &SimpleExpr,
    search: &SearchFilter,
) -> Select<E> {
    if search.values.is_empty() {
        return select;
    }

    let lhs: SimpleExpr = if search.case_insensitive {
        Expr::expr(Func::lower(col.clone()))
    } else {
        col.clone()
    };

    let mut any = Condition::any();
    for raw in &search.values {
        let needle = if search.case_insensitive {
            raw.to_lowercase()
        } else {
            raw.clone()
        };
        let escaped = escape_like(&needle);
        let cond_expr = match search.strategy {
            SearchStrategy::Exact => lhs.clone().eq(needle),
            SearchStrategy::Partial => lhs.clone().like(like_pattern(format!("%{escaped}%"))),
            SearchStrategy::Start => lhs.clone().like(like_pattern(format!("{escaped}%"))),
            SearchStrategy::End => lhs.clone().like(like_pattern(format!("%{escaped}"))),
            SearchStrategy::WordStart => {
                let mut word = Condition::any();
                word = word.add(lhs.clone().like(like_pattern(format!("{escaped}%"))));
                word = word.add(lhs.clone().like(like_pattern(format!("% {escaped}%"))));
                any = any.add(word);
                continue;
            }
        };
        any = any.add(cond_expr);
    }

    select.filter(any)
}

fn apply_exact_scalars<E: EntityTrait>(
    select: Select<E>,
    col: &SimpleExpr,
    scalars: &[FilterScalar],
) -> Select<E> {
    if scalars.is_empty() {
        return select;
    }
    let mut any = Condition::any();
    for scalar in scalars {
        any = any.add(col.clone().eq(scalar_to_sea_value(scalar)));
    }
    select.filter(any)
}

fn apply_range<E: EntityTrait>(
    mut select: Select<E>,
    col: &SimpleExpr,
    range: &RangeFilter<FilterScalar>,
) -> Select<E> {
    if let Some(gt) = &range.gt {
        select = select.filter(col.clone().gt(scalar_to_sea_value(gt)));
    }
    if let Some(gte) = &range.gte {
        select = select.filter(col.clone().gte(scalar_to_sea_value(gte)));
    }
    if let Some(lt) = &range.lt {
        select = select.filter(col.clone().lt(scalar_to_sea_value(lt)));
    }
    if let Some(lte) = &range.lte {
        select = select.filter(col.clone().lte(scalar_to_sea_value(lte)));
    }
    if let Some((lo, hi)) = &range.between {
        select = select.filter(
            col.clone()
                .between(scalar_to_sea_value(lo), scalar_to_sea_value(hi)),
        );
    }
    select
}

fn apply_date<E: EntityTrait>(
    mut select: Select<E>,
    col: &SimpleExpr,
    date: &DateFilter,
) -> Select<E> {
    let inc_before = date.null_management == DateNullManagement::IncludeNullBefore;
    let inc_after = date.null_management == DateNullManagement::IncludeNullAfter;

    if let Some(before) = date.before {
        select = filter_with_optional_null(select, col, col.clone().lte(before), inc_before);
    }
    if let Some(strictly_before) = date.strictly_before {
        select =
            filter_with_optional_null(select, col, col.clone().lt(strictly_before), inc_before);
    }
    if let Some(after) = date.after {
        select = filter_with_optional_null(select, col, col.clone().gte(after), inc_after);
    }
    if let Some(strictly_after) = date.strictly_after {
        select = filter_with_optional_null(select, col, col.clone().gt(strictly_after), inc_after);
    }
    select
}

fn filter_with_optional_null<E: EntityTrait>(
    select: Select<E>,
    col: &SimpleExpr,
    expr: SimpleExpr,
    include_null: bool,
) -> Select<E> {
    if include_null {
        select.filter(Condition::any().add(expr).add(col.clone().is_null()))
    } else {
        select.filter(expr)
    }
}

fn scalar_to_sea_value(scalar: &FilterScalar) -> Value {
    match scalar {
        FilterScalar::Int(v) => Value::BigInt(Some(*v)),
        FilterScalar::Float(v) => Value::Double(Some(*v)),
        FilterScalar::Decimal(v) => Value::Decimal(Some(*v)),
        FilterScalar::Uuid(v) => Value::Uuid(Some(*v)),
        FilterScalar::String(v) => Value::String(Some(v.clone())),
    }
}

fn escape_like(input: &str) -> String {
    input
        .replace('!', "!!")
        .replace('%', "!%")
        .replace('_', "!_")
}

fn like_pattern(pattern: String) -> LikeExpr {
    LikeExpr::new(pattern).escape('!')
}
