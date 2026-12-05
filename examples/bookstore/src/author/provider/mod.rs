//! State providers for [`crate::author::Author`].

pub mod collection;
pub mod item;

pub use collection::AuthorCollectionProvider;
pub use item::AuthorItemProvider;
