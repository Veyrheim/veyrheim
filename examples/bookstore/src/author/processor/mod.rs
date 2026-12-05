//! State processors for [`crate::author::Author`].

pub mod create;
pub mod delete;
pub mod update;

pub use create::CreateAuthorProcessor;
pub use delete::DeleteAuthorProcessor;
pub use update::UpdateAuthorProcessor;
