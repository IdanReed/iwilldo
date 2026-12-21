//! Background jobs (ADR 0003 §Server): the trash purge every
//! `IWILLDO_PURGE_INTERVAL_SECS` (15 minutes). Recurring generation needs no
//! job: it runs before every MCP/REST access of a space (throttled), and
//! devices generate on their own.

use crate::{AppState, SharedState, space};

/// Tombstones every task trashed more than 30 days ago (`ops::purge_expired`)
/// in every space the server holds (`ServerStore::space_ids`), writing
/// through the domain with the server's node. Returns how many tasks it
/// purged.
pub async fn purge_trash(state: &AppState) -> usize {
    let spaces = match state.blocking(|inner| Ok(inner.store().space_ids()?)).await {
        Ok(spaces) => spaces,
        Err(e) => {
            tracing::error!(error = %e.message, "trash purge: can't list the spaces");
            return 0;
        }
    };
    let mut total = 0;
    for id in spaces {
        match state.blocking(move |inner| space::purge(inner, id)).await {
            Ok((purged, seq)) => {
                total += purged;
                if let Some(seq) = seq {
                    state.notify(id, seq);
                }
                if purged > 0 {
                    tracing::info!(space = %id, purged, "purged expired trash");
                }
            }
            Err(e) => tracing::error!(space = %id, error = %e.message, "trash purge failed"),
        }
    }
    total
}

/// Runs the jobs until the server shuts down.
pub(crate) async fn run(state: SharedState) {
    let period = state.config.purge_interval;
    let mut stop = state.shutdown.subscribe();
    let mut interval = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            () = crate::stopped(&mut stop) => return,
            _ = interval.tick() => {
                purge_trash(&state).await;
            }
        }
    }
}
