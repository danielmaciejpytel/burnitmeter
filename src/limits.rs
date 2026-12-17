//! Limit snapshots: data model, freshness rules, texts and JSON form.

use crate::time;
use serde_json::{json, Map, Value};

pub const WEEKLY: &str = "7 dni";

#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    pub name: String,
    pub used: f64,
    /// Unix seconds.
    pub reset: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    /// Unix milliseconds.
    pub time: i64,
    pub limits: Vec<Limit>,
    /// Read from Codex session files instead of the live account.
    pub cached: bool,
    /// Read from the usage history of Claude Desktop.
    pub claude_desktop: bool,
}

impl Snapshot {
    pub fn is_fresh(&self, now: i64) -> bool {
        now - self.time < if self.claude_desktop { 35 } else { 10 } * 60_000
    }

    /// Smallest remaining percentage among limits that are still valid.
    pub fn remaining(&self, now: i64) -> Option<f64> {
        if !self.is_fresh(now) {
            return None;
        }
        self.limits
            .iter()
            .filter(|limit| limit.is_current(now))
            .map(|limit| 100.0 - limit.used)
            .min_by(f64::total_cmp)
    }

    pub fn to_json(&self) -> Value {
        json!({
            "Time": time::iso_local(self.time),
            "Limits": self.limits.iter().map(|limit| json!({
                "Name": limit.name, "Used": limit.used, "Reset": limit.reset
            })).collect::<Vec<_>>(),
            "Cached": self.cached,
            "ClaudeDesktop": self.claude_desktop,
        })
    }

    pub fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            time: time::parse_iso(value.get("Time")?.as_str()?)?,
            limits: value
                .get("Limits")?
                .as_array()?
                .iter()
                .filter_map(|limit| {
                    Some(Limit {
                        name: limit.get("Name")?.as_str()?.to_owned(),
                        used: limit.get("Used")?.as_f64()?,
                        reset: limit.get("Reset").and_then(Value::as_i64),
                    })
                })
                .collect(),
            cached: value.get("Cached").and_then(Value::as_bool).unwrap_or(false),
            claude_desktop: value.get("ClaudeDesktop").and_then(Value::as_bool).unwrap_or(false),
        })
    }
}

impl Limit {
    pub fn is_current(&self, now: i64) -> bool {
        self.reset.is_none_or(|reset| reset > now / 1000)
    }
}

/// Whole percent, rounded half up like the original application.
fn percent(value: f64) -> i64 {
    value.round() as i64
}

pub fn heading(name: &str, snapshot: Option<&Snapshot>, now: i64) -> String {
    match snapshot.and_then(|snapshot| snapshot.remaining(now)) {
        Some(remaining) => format!("{name} · {}% wolne", percent(remaining)),
        None => format!("{name} · brak aktualnych danych"),
    }
}

/// Lines of a submenu; `empty` is shown when there is no reading at all.
pub fn details(snapshot: Option<&Snapshot>, empty: &str, now: i64) -> Vec<String> {
    let Some(snapshot) = snapshot else {
        return vec![empty.to_owned()];
    };
    let mut lines: Vec<String> = snapshot
        .limits
        .iter()
        .map(|limit| {
            let left = percent(100.0 - limit.used);
            let value = if !snapshot.is_fresh(now) {
                format!("{left}% wolne (archiwalne)")
            } else if limit.is_current(now) {
                format!("{left}% wolne")
            } else {
                "czeka na nowy odczyt".to_owned()
            };
            let reset = limit
                .reset
                .map(|seconds| format!("  ·  reset {}", time::short_local(seconds * 1000)))
                .unwrap_or_default();
            format!("{}  ·  {value}{reset}", limit.name)
        })
        .collect();
    let source = if snapshot.claude_desktop {
        " · Claude Desktop"
    } else if snapshot.cached {
        " · ostatnie dane sesji"
    } else {
        ""
    };
    lines.push(format!("Odczyt {}{source}", time::short_local(snapshot.time)));
    lines
}

/// Reads one limit window such as `{"used_percent": 12, "resets_at": 1797525484}`.
pub fn window(parent: &Value, key: &str, name: &str, used_key: &str, reset_key: &str) -> Option<Limit> {
    let window: &Map<String, Value> = parent.get(key)?.as_object()?;
    let used = window.get(used_key)?.as_f64().filter(|used| used.is_finite())?;
    let reset = window
        .get(reset_key)
        .and_then(Value::as_i64)
        .filter(|seconds| (1..253_402_300_799).contains(seconds));
    Some(Limit { name: name.to_owned(), used: used.clamp(0.0, 100.0), reset })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_797_500_000_000;

    fn snapshot(limits: Vec<Limit>) -> Snapshot {
        Snapshot { time: NOW, limits, cached: false, claude_desktop: false }
    }

    fn limit(used: f64, reset: Option<i64>) -> Limit {
        Limit { name: WEEKLY.into(), used, reset }
    }

    #[test]
    fn smallest_valid_limit_is_shown() {
        let data = snapshot(vec![limit(45.0, None), limit(81.5, Some(NOW / 1000 + 60)), limit(99.0, Some(NOW / 1000))]);
        assert_eq!(data.remaining(NOW), Some(18.5));
        assert_eq!(heading("Codex", Some(&data), NOW), "Codex · 19% wolne");
    }

    #[test]
    fn old_data_is_marked() {
        let mut data = snapshot(vec![limit(45.0, None)]);
        let later = NOW + 11 * 60_000;
        assert_eq!(heading("Codex", Some(&data), later), "Codex · brak aktualnych danych");
        assert_eq!(details(Some(&data), "", later)[0], "7 dni  ·  55% wolne (archiwalne)");
        data.claude_desktop = true;
        assert!(data.is_fresh(later));
        assert!(!data.is_fresh(NOW + 35 * 60_000));
    }

    #[test]
    fn passed_reset_waits_for_reading() {
        let data = snapshot(vec![limit(45.0, Some(NOW / 1000 - 1))]);
        assert_eq!(data.remaining(NOW), None);
        assert!(details(Some(&data), "", NOW)[0].starts_with("7 dni  ·  czeka na nowy odczyt  ·  reset "));
    }

    #[test]
    fn json_round_trip() {
        let data = snapshot(vec![limit(45.0, Some(1_797_688_800)), limit(0.0, None)]);
        assert_eq!(Snapshot::from_json(&data.to_json()), Some(data));
    }
}
