//! Smart Adaptive schedule: when the hidden browser should read the Claude account next.
//!
//! The browser is started only for a reading and closed again, so every reading costs a
//! browser start. Readings are frequent while Claude is in use or the value is moving,
//! rare while nothing changes, and a fresh reading of the same account from a local file
//! postpones the next one.

/// Interval while Claude is in use or the value changed recently.
pub const ACTIVE_MS: i64 = 60_000;
/// Interval while nothing happens. Readings count as current for 10 minutes.
pub const IDLE_MS: i64 = 300_000;
/// How long a sign of local Claude use keeps the active interval.
pub const ACTIVITY_MS: i64 = 180_000;
/// Unchanged readings in a row before the schedule calms down.
const STABLE_READS: u32 = 3;
/// After the weekly limit resets, the next reading follows this soon.
const AFTER_RESET_MS: i64 = 30_000;
/// Returning to the computer reads at once unless a reading started this recently.
const WAKE_MS: i64 = 30_000;
const SIGN_IN_MS: i64 = 15 * 60_000;
const BUSY_MS: i64 = 120_000;
const ERROR_MS: i64 = 45_000;
const BUSY_MAX_MS: i64 = 15 * 60_000;
const ERROR_MAX_MS: i64 = 10 * 60_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    /// No reading finished yet.
    Nothing,
    Success,
    /// The account is not signed in or no organization is selected: only the user can help.
    SignIn,
    /// Too many requests; the site may say how long to wait.
    Busy { retry_ms: Option<i64> },
    /// Network, site or browser error.
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    last_attempt: Option<i64>,
    /// When the last failed reading ended; waits after a failure count from here.
    failed_at: Option<i64>,
    outcome: Outcome,
    failures: u32,
    stable: u32,
    last_value: Option<f64>,
    activity: Option<i64>,
    wake: bool,
}

impl Default for Plan {
    fn default() -> Self {
        Self { last_attempt: None, failed_at: None, outcome: Outcome::Nothing, failures: 0, stable: 0, last_value: None, activity: None, wake: false }
    }
}

fn doubled(start: i64, failures: u32, max: i64) -> i64 {
    start.saturating_mul(1 << failures.saturating_sub(1).min(10)).min(max)
}

impl Plan {
    pub fn attempt(&mut self, now: i64) {
        self.last_attempt = Some(now);
        self.wake = false;
    }

    pub fn success(&mut self, value: Option<f64>) {
        self.outcome = Outcome::Success;
        self.failures = 0;
        if value == self.last_value {
            self.stable = self.stable.saturating_add(1);
        } else {
            self.stable = 0;
            self.last_value = value;
        }
    }

    pub fn failure(&mut self, outcome: Outcome, now: i64) {
        self.outcome = outcome;
        self.failed_at = Some(now);
        self.failures = self.failures.saturating_add(1);
    }

    /// Claude is being used on this computer.
    pub fn activity(&mut self, now: i64) {
        self.activity = Some(now);
    }

    /// The user is back after a locked session or a dark screen.
    pub fn wake(&mut self) {
        self.wake = true;
    }

    /// Milliseconds since the last reading started; very large when there was none.
    pub fn since_attempt(&self, now: i64) -> i64 {
        self.last_attempt.map_or(i64::MAX, |last| now - last)
    }

    pub fn active(&self, now: i64) -> bool {
        self.stable < STABLE_READS || self.activity.is_some_and(|time| now - time < ACTIVITY_MS)
    }

    /// Milliseconds until the next reading.
    /// `newest_local`: time of the newest local reading of the same account.
    /// `reset_ms`: when the weekly limit resets, if known.
    pub fn delay(&self, now: i64, newest_local: Option<i64>, reset_ms: Option<i64>) -> i64 {
        let Some(last) = self.last_attempt else { return 0 };
        if self.wake && now - last >= WAKE_MS {
            return 0;
        }
        let ended = self.failed_at.unwrap_or(last).max(last);
        let due = match self.outcome {
            Outcome::Nothing | Outcome::Success => {
                let interval = if self.active(now) { ACTIVE_MS } else { IDLE_MS };
                let due = last.max(newest_local.unwrap_or(i64::MIN)) + interval;
                match reset_ms {
                    Some(reset) if reset > last && reset + AFTER_RESET_MS < due => reset + AFTER_RESET_MS,
                    _ => due,
                }
            }
            Outcome::SignIn => ended + SIGN_IN_MS,
            Outcome::Busy { retry_ms } => {
                ended + doubled(BUSY_MS, self.failures, BUSY_MAX_MS).max(retry_ms.unwrap_or(0).min(BUSY_MAX_MS))
            }
            Outcome::Error => ended + doubled(ERROR_MS, self.failures, ERROR_MAX_MS),
        };
        (due - now).max(0)
    }
}

/// `Retry-After` in seconds; the date form is ignored.
pub fn retry_after(text: Option<&str>) -> Option<i64> {
    text?.trim().parse::<i64>().ok().filter(|seconds| (0..=86_400).contains(seconds)).map(|seconds| seconds * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_797_500_000_000;

    fn read(plan: &mut Plan, at: i64, value: f64) {
        plan.attempt(at);
        plan.success(Some(value));
    }

    #[test]
    fn first_reading_is_immediate() {
        assert_eq!(Plan::default().delay(T, None, None), 0);
    }

    #[test]
    fn calms_down_after_unchanged_readings() {
        let mut plan = Plan::default();
        read(&mut plan, T, 40.0);
        assert_eq!(plan.delay(T, None, None), ACTIVE_MS);
        for step in 1..=3 {
            read(&mut plan, T + step * ACTIVE_MS, 40.0);
        }
        let last = T + 3 * ACTIVE_MS;
        assert_eq!(plan.delay(last, None, None), IDLE_MS);
        // A changed value makes it frequent again.
        read(&mut plan, last + IDLE_MS, 41.0);
        assert_eq!(plan.delay(last + IDLE_MS, None, None), ACTIVE_MS);
    }

    #[test]
    fn local_use_of_claude_keeps_the_short_interval() {
        let mut plan = Plan::default();
        for step in 0..4 {
            read(&mut plan, T + step * ACTIVE_MS, 40.0);
        }
        let last = T + 3 * ACTIVE_MS;
        plan.activity(last + 10_000);
        assert_eq!(plan.delay(last + 10_000, None, None), ACTIVE_MS - 10_000);
        assert!(!plan.active(last + 10_000 + ACTIVITY_MS));
        // Activity long after the last reading starts one at once.
        plan.activity(last + 200_000);
        assert_eq!(plan.delay(last + 200_000, None, None), 0);
    }

    #[test]
    fn fresh_local_reading_postpones_the_browser() {
        let mut plan = Plan::default();
        read(&mut plan, T, 40.0);
        assert_eq!(plan.delay(T + 50_000, Some(T + 40_000), None), ACTIVE_MS - 10_000);
        assert_eq!(plan.delay(T + 50_000, Some(T - 1), None), 10_000);
    }

    #[test]
    fn reading_follows_the_reset() {
        let mut plan = Plan::default();
        for step in 0..4 {
            read(&mut plan, T + step * ACTIVE_MS, 40.0);
        }
        let last = T + 3 * ACTIVE_MS;
        assert_eq!(plan.delay(last, None, Some(last + 60_000)), 60_000 + AFTER_RESET_MS);
        assert_eq!(plan.delay(last, None, Some(last - 1)), IDLE_MS);
    }

    #[test]
    fn failures_back_off() {
        let mut plan = Plan::default();
        plan.attempt(T);
        plan.failure(Outcome::Error, T);
        assert_eq!(plan.delay(T, None, None), ERROR_MS);
        plan.failure(Outcome::Error, T);
        assert_eq!(plan.delay(T, None, None), 2 * ERROR_MS);
        for _ in 0..10 {
            plan.failure(Outcome::Error, T);
        }
        assert_eq!(plan.delay(T, None, None), ERROR_MAX_MS);
        plan.failure(Outcome::SignIn, T);
        assert_eq!(plan.delay(T, None, None), SIGN_IN_MS);
        let mut busy = Plan::default();
        busy.attempt(T);
        busy.failure(Outcome::Busy { retry_ms: Some(300_000) }, T);
        assert_eq!(busy.delay(T, None, None), 300_000);
        busy.failure(Outcome::Busy { retry_ms: None }, T);
        assert_eq!(busy.delay(T, None, None), 2 * BUSY_MS);
        read(&mut busy, T + 1, 40.0);
        assert_eq!(busy.delay(T + 1, None, None), ACTIVE_MS);
    }

    #[test]
    fn wait_after_a_failure_counts_from_its_end() {
        let mut plan = Plan::default();
        plan.attempt(T);
        plan.failure(Outcome::Error, T + 60_000);
        assert_eq!(plan.delay(T + 60_000, None, None), ERROR_MS);
    }

    #[test]
    fn returning_user_gets_a_reading_at_once() {
        let mut plan = Plan::default();
        for step in 0..4 {
            read(&mut plan, T + step * ACTIVE_MS, 40.0);
        }
        let last = T + 3 * ACTIVE_MS;
        plan.wake();
        assert_eq!(plan.delay(last + 10_000, None, None), IDLE_MS - 10_000);
        assert_eq!(plan.delay(last + WAKE_MS, None, None), 0);
        plan.attempt(last + WAKE_MS);
        assert_eq!(plan.delay(last + WAKE_MS, None, None), IDLE_MS);
    }

    #[test]
    fn retry_after_seconds() {
        assert_eq!(retry_after(Some(" 120 ")), Some(120_000));
        assert_eq!(retry_after(Some("Wed, 21 Oct 2026 07:28:00 GMT")), None);
        assert_eq!(retry_after(None), None);
    }
}
