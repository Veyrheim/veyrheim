//! Request observability [`LifecycleHook`] [`AuditHook`].

use std::future::Future;

use veyrheim::{ApiError, HookEvent, HookStage, LifecycleHook, Principal};

/// Emits structured `tracing` events for write and security-sensitive API operations.
#[derive(Debug, Default, Clone, Copy)]
pub struct AuditHook;

impl LifecycleHook for AuditHook {
    fn on_event(&self, event: &HookEvent<'_>) -> impl Future<Output = Result<(), ApiError>> + Send {
        if matches!(event.stage, HookStage::PostProcess) {
            tracing::info!(
                resource = event.resource.short_name,
                operation = event.operation.name,
                method = event.operation.method.as_str(),
                user = event.user.map_or("anonymous", Principal::subject),
                "korsholm operation completed"
            );
        } else {
            tracing::debug!(
                stage = ?event.stage,
                resource = event.resource.short_name,
                operation = event.operation.name,
                user = event.user.map(Principal::subject),
                "korsholm lifecycle stage"
            );
        }
        std::future::ready(Ok(()))
    }
}
