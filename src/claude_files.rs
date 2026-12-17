//! Claude readings that need no browser: the status line of Claude Code and the
//! usage history kept by Claude Desktop.

use crate::limits::{window, Limit, Snapshot, WEEKLY};
use crate::{paths, time};
use serde_json::Value;
use std::{fs, io::Read};

/// `--claude-status`: stores the limits that Claude Code passes to its status line.
pub fn capture_status_line() {
    let mut input = Vec::new();
    if std::io::stdin().lock().read_to_end(&mut input).is_err() {
        return;
    }
    let Ok(data) = serde_json::from_slice::<Value>(&input) else { return };
    let Some(rate) = data.get("rate_limits") else { return };
    let limits = status_line_limits(rate);
    if limits.is_empty() {
        return;
    }
    let snapshot = Snapshot { time: time::now(), limits, cached: false, claude_desktop: false };
    let _ = paths::write_atomic(&paths::data().join("claude_limits.json"), &snapshot.to_json().to_string());
}

fn status_line_limits(rate: &Value) -> Vec<Limit> {
    [("five_hour", "5 h"), ("seven_day", WEEKLY)]
        .into_iter()
        .filter_map(|(key, name)| window(rate, key, name, "used_percentage", "resets_at"))
        .collect()
}

/// Newest reading from the status line or Claude Desktop.
pub fn read() -> Option<Snapshot> {
    let status_line = fs::read(paths::data().join("claude_limits.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .and_then(|value: Value| Snapshot::from_json(&value));
    let desktop = read_desktop();
    match (desktop, status_line) {
        (Some(desktop), Some(cli)) => Some(if desktop.time > cli.time { desktop } else { cli }),
        (desktop, cli) => desktop.or(cli),
    }
}

fn read_desktop() -> Option<Snapshot> {
    let root = paths::home().join(r"AppData\Local\Claude-Data");
    fs::read_dir(root)
        .ok()?
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().to_ascii_lowercase().starts_with("claude_"))
        .filter_map(|entry| fs::read(entry.path().join("plan-usage-history.json")).ok())
        .filter_map(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .filter_map(|data| newest_sample(&data))
        .max_by_key(|snapshot| snapshot.time)
}

fn newest_sample(data: &Value) -> Option<Snapshot> {
    let (time, usage) = data
        .get("samples")?
        .as_array()?
        .iter()
        .filter_map(|sample| {
            let time = sample.get("t")?.as_i64().filter(|ms| (1..253_402_300_800_000).contains(ms))?;
            Some((time, sample.get("u").filter(|usage| usage.is_object())?))
        })
        .max_by_key(|(time, _)| *time)?;
    // The newest sample counts even when the account no longer reports limits.
    let limits = [("fh", "5 h"), ("sd", WEEKLY)]
        .into_iter()
        .filter_map(|(key, name)| {
            let used = usage.get(key)?.as_f64().filter(|used| used.is_finite() && *used >= 0.0)?;
            Some(Limit { name: name.to_owned(), used: used.min(100.0), reset: None })
        })
        .collect();
    Some(Snapshot { time, limits, cached: false, claude_desktop: true })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn newest_desktop_sample_wins() {
        let data = json!({"samples": [
            {"t": 1794664646338i64, "u": {"sd": 94, "fh": 12}},
            {"t": 1794741702904i64, "u": {"sd": 160.5}},
            {"t": "bad", "u": {"sd": 1}},
            {"t": 1794664646339i64, "u": {"sd": 3}}]});
        let snapshot = newest_sample(&data).unwrap();
        assert_eq!(snapshot.time, 1794741702904);
        assert_eq!(snapshot.limits, [Limit { name: WEEKLY.into(), used: 100.0, reset: None }]);
        assert!(newest_sample(&json!({"samples": []})).is_none());
    }

    #[test]
    fn status_line_limits_are_read() {
        let rate = json!({"five_hour": {"used_percentage": 12.5, "resets_at": 1797525484}, "seven_day": {"used_percentage": "x"}});
        assert_eq!(status_line_limits(&rate), [Limit { name: "5 h".into(), used: 12.5, reset: Some(1797525484) }]);
    }
}
