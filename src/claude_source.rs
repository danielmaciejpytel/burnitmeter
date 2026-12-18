//! Chooses the Claude reading to show when several sources know the weekly limit.
//!
//! The signed-in claude.ai account is the reference. A local reading counts only when it
//! provably belongs to the same account: Claude Desktop names the organization, the status
//! line of Claude Code only gives the reset time, which must match the account's own.
//! Without a connected account the newest local reading is shown, as before.

use crate::limits::{Snapshot, WEEKLY};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Origin {
    Web,
    Desktop,
    StatusLine,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub snapshot: Snapshot,
    /// Organization of the account, when the source names it.
    pub org: Option<String>,
    pub origin: Origin,
}

/// Two reset times further apart than this belong to different limit windows.
const SAME_RESET_SECONDS: i64 = 120;

fn weekly_reset(snapshot: &Snapshot) -> Option<i64> {
    snapshot.limits.iter().find(|limit| limit.name == WEEKLY).and_then(|limit| limit.reset)
}

/// True when `local` is known to come from the same account as `web`.
fn same_account(web: &Reading, local: &Reading) -> bool {
    match local.origin {
        Origin::Web => false,
        Origin::Desktop => web.org.is_some() && web.org == local.org,
        Origin::StatusLine => weekly_reset(&web.snapshot)
            .zip(weekly_reset(&local.snapshot))
            .is_some_and(|(a, b)| (a - b).abs() <= SAME_RESET_SECONDS),
    }
}

/// The newest reading of the connected account, or the newest local one without an account.
pub fn choose(web: Option<&Reading>, local: &[Reading]) -> Option<Snapshot> {
    let Some(web) = web else {
        return local.iter().max_by_key(|reading| reading.snapshot.time).map(|reading| reading.snapshot.clone());
    };
    let Some(newer) = local
        .iter()
        .filter(|reading| reading.snapshot.time > web.snapshot.time && same_account(web, reading))
        .max_by_key(|reading| reading.snapshot.time)
    else {
        return Some(web.snapshot.clone());
    };
    let mut snapshot = newer.snapshot.clone();
    // Claude Desktop keeps no reset time; the account's one still holds inside the same window.
    if let Some(reset) = weekly_reset(&web.snapshot).filter(|reset| *reset > snapshot.time / 1000) {
        for limit in snapshot.limits.iter_mut().filter(|limit| limit.name == WEEKLY && limit.reset.is_none()) {
            limit.reset = Some(reset);
        }
    }
    Some(snapshot)
}

/// Time of the newest local reading of the connected account, if any.
pub fn newest_local(web: Option<&Reading>, local: &[Reading]) -> Option<i64> {
    let web = web?;
    local.iter().filter(|reading| same_account(web, reading)).map(|reading| reading.snapshot.time).max()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::Limit;

    const ORG: &str = "eca4518b-7e73-4d9a-b1a9-afc9f0b99a45";
    const RESET: i64 = 1_797_688_800;

    fn reading(origin: Origin, time: i64, used: f64, reset: Option<i64>, org: Option<&str>) -> Reading {
        let limits = vec![Limit { name: WEEKLY.into(), used, reset }];
        let claude_desktop = origin == Origin::Desktop;
        Reading {
            snapshot: Snapshot { time, limits, cached: false, claude_desktop },
            org: org.map(str::to_owned),
            origin,
        }
    }

    fn web() -> Reading {
        reading(Origin::Web, 1_000_000, 40.0, Some(RESET), Some(ORG))
    }

    #[test]
    fn without_account_the_newest_local_reading_wins() {
        let local = [
            reading(Origin::Desktop, 5, 10.0, None, Some(ORG)),
            reading(Origin::StatusLine, 9, 20.0, Some(RESET), None),
        ];
        assert_eq!(choose(None, &local).unwrap().limits[0].used, 20.0);
        assert_eq!(choose(None, &[]), None);
        assert_eq!(newest_local(None, &local), None);
    }

    #[test]
    fn newer_desktop_reading_of_the_same_organization_wins_and_keeps_the_reset() {
        let local = [reading(Origin::Desktop, 2_000_000, 45.0, None, Some(ORG))];
        let chosen = choose(Some(&web()), &local).unwrap();
        assert_eq!(chosen.limits, [Limit { name: WEEKLY.into(), used: 45.0, reset: Some(RESET) }]);
        assert!(chosen.claude_desktop);
        assert_eq!(newest_local(Some(&web()), &local), Some(2_000_000));
    }

    #[test]
    fn readings_of_another_or_unknown_account_are_ignored() {
        let local = [
            reading(Origin::Desktop, 2_000_000, 90.0, None, Some("00000000-0000-0000-0000-000000000000")),
            reading(Origin::Desktop, 3_000_000, 91.0, None, None),
            reading(Origin::StatusLine, 4_000_000, 92.0, Some(RESET + 3600), None),
            reading(Origin::StatusLine, 5_000_000, 93.0, None, None),
        ];
        assert_eq!(choose(Some(&web()), &local).unwrap().limits[0].used, 40.0);
        assert_eq!(newest_local(Some(&web()), &local), None);
        let mut anonymous = web();
        anonymous.org = None;
        assert_eq!(choose(Some(&anonymous), &local[1..2]).unwrap().limits[0].used, 40.0);
    }

    #[test]
    fn status_line_with_the_same_reset_counts() {
        let local = [reading(Origin::StatusLine, 2_000_000, 47.0, Some(RESET + 1), None)];
        assert_eq!(choose(Some(&web()), &local).unwrap().limits[0].used, 47.0);
    }

    #[test]
    fn older_local_reading_does_not_replace_the_account() {
        let local = [reading(Origin::Desktop, 999_999, 10.0, None, Some(ORG))];
        assert_eq!(choose(Some(&web()), &local), Some(web().snapshot));
    }

    #[test]
    fn reset_is_not_copied_into_the_next_window() {
        let after_reset = (RESET + 10) * 1000;
        let local = [reading(Origin::Desktop, after_reset, 2.0, None, Some(ORG))];
        assert_eq!(choose(Some(&web()), &local).unwrap().limits[0].reset, None);
    }
}
