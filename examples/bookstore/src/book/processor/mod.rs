//! State processors for [`crate::book::Book`].

pub mod create;
pub mod delete;
pub mod discount;
pub mod update;

pub use create::CreateBookProcessor;
pub use delete::DeleteBookProcessor;
pub use discount::{ApplyBookDiscountProcessor, DiscountInput, DiscountOutput};
pub use update::UpdateBookProcessor;
