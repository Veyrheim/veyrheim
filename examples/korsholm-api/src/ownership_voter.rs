//! Resource ownership authorization voter [`OwnershipVoter`] for `OWNERSHIP_ACCESS`.

use std::any::Any;
use std::future::Future;

use uuid::Uuid;
use veyrheim::{Principal, SecurityVoter, Vote};

use crate::address::Address;
use crate::cart::Cart;
use crate::order::Order;
use crate::review::Review;

/// Grants `OWNERSHIP_ACCESS` to administrators (`ROLE_ADMIN`) or to the authenticated customer
/// who owns the loaded resource (`Address`, `Cart`, `Order`, or `Review`).
#[derive(Debug, Default, Clone, Copy)]
pub struct OwnershipVoter;

impl SecurityVoter for OwnershipVoter {
    fn supports(&self, attribute: &str, resource_type: &'static str) -> bool {
        attribute == "OWNERSHIP_ACCESS"
            && matches!(resource_type, "Address" | "Cart" | "Order" | "Review")
    }

    fn vote(
        &self,
        _attribute: &str,
        subject: Option<&(dyn Any + Send + Sync)>,
        previous_data: Option<&(dyn Any + Send + Sync)>,
        user: Option<&Principal>,
    ) -> impl Future<Output = Vote> + Send {
        let Some(principal) = user else {
            return std::future::ready(Vote::Denied);
        };
        if principal.has_role("ROLE_ADMIN") {
            return std::future::ready(Vote::Granted);
        }
        let Ok(caller_id) = Uuid::parse_str(principal.subject()) else {
            return std::future::ready(Vote::Denied);
        };

        let target = previous_data.or(subject);
        let owner_id = target.and_then(extract_owner_id);
        let decision = match owner_id {
            Some(owner) if owner == caller_id => Vote::Granted,
            _ => Vote::Denied,
        };
        std::future::ready(decision)
    }
}

fn extract_owner_id(any: &(dyn Any + Send + Sync)) -> Option<Uuid> {
    if let Some(addr) = any.downcast_ref::<Address>() {
        return Some(*addr.user.id());
    }
    if let Some(cart) = any.downcast_ref::<Cart>() {
        return Some(*cart.user.id());
    }
    if let Some(order) = any.downcast_ref::<Order>() {
        return Some(*order.user.id());
    }
    if let Some(review) = any.downcast_ref::<Review>() {
        return Some(*review.user.id());
    }
    None
}
