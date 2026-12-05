//! State processors for [`crate::review::Review`].

pub mod create;
pub mod delete;

pub use create::CreateReviewProcessor;
pub use delete::DeleteReviewProcessor;
