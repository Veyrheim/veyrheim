//! State processors for [`crate::book::Book`].

pub mod create;
pub mod delete;
pub mod update;

pub use create::CreateBookProcessor;
pub use delete::DeleteBookProcessor;
pub use update::UpdateBookProcessor;
