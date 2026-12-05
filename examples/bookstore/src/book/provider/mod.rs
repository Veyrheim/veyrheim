//! State providers for [`crate::book::Book`].

pub mod author_books;
pub mod collection;
pub mod item;

pub use author_books::AuthorBooksCollectionProvider;
pub use collection::BookCollectionProvider;
pub use item::BookItemProvider;
