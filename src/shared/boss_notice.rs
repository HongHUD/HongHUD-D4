use serde::{Deserialize, Serialize};

pub const PERIOD: i64 = 210 * 60;

// Regular rotation, 2026-12-14 19:00 UTC. Temporary events can differ.
pub const ANCHOR: i64 = 1_797_274_800;

/// At the exact boundary the countdown already belongs to the next spawn.
pub fn next_spawn(now: i64) -> i64 {
    now + PERIOD - (now - ANCHOR).rem_euclid(PERIOD)
}

// The desktop publishes deadlines only on state changes. The overlay uses its own clock.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BossNotice {
    pub preview_until: Option<i64>,
    pub target: Option<i64>,
    pub pinned_next: Option<i64>,
}
