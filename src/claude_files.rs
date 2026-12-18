//! Claude readings that need no browser: the status line of Claude Code and the
//! usage history kept by Claude Desktop.

use crate::claude_source::{Origin, Reading};
use crate::limits::{window, Limit, Snapshot, WEEKLY};
use crate::{paths, time};
use serde_json::Value;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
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
    let _ = paths::write_atomic(&status_line_file(), &snapshot.to_json().to_string());
}

fn status_line_limits(rate: &Value) -> Vec<Limit> {
    [("five_hour", "5 h"), ("seven_day", WEEKLY)]
        .into_iter()
        .filter_map(|(key, name)| window(rate, key, name, "used_percentage", "resets_at"))
        .collect()
}

/// Newest reading from the status line or Claude Desktop.
pub fn read() -> Option<Snapshot> {
    readings().into_iter().map(|reading| reading.snapshot).max_by_key(|snapshot| snapshot.time)
}

/// Every local reading: the status line and each Claude Desktop account.
pub fn readings() -> Vec<Reading> {
    let mut result: Vec<Reading> = cached(&status_line_file(), |bytes| {
        let value: Value = serde_json::from_slice(bytes).ok()?;
        Some(Reading { snapshot: Snapshot::from_json(&value)?, org: None, origin: Origin::StatusLine })
    })
    .into_iter()
    .collect();
    result.extend(desktop_files().iter().filter_map(|file| {
        cached(file, |bytes| {
            let (snapshot, org) = newest_sample(&serde_json::from_slice(bytes).ok()?)?;
            Some(Reading { snapshot, org, origin: Origin::Desktop })
        })
    }));
    result
}

pub fn status_line_file() -> PathBuf {
    paths::data().join("claude_limits.json")
}

/// Folder of Claude Desktop data, one subfolder per installation.
pub fn desktop_root() -> PathBuf {
    paths::home().join(r"AppData\Local\Claude-Data")
}

pub fn desktop_folders() -> Vec<PathBuf> {
    fs::read_dir(desktop_root())
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| entry.file_name().to_string_lossy().to_ascii_lowercase().starts_with("claude_"))
                .map(|entry| entry.path())
                .collect()
        })
        .unwrap_or_default()
}

fn desktop_files() -> Vec<PathBuf> {
    desktop_folders().into_iter().map(|folder| folder.join("plan-usage-history.json")).collect()
}

/// Parsed files by path, read again only when their size or time changes.
type Entry = (PathBuf, Option<(u64, SystemTime)>, Option<Reading>);
thread_local!(static CACHE: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) });

fn cached(path: &Path, parse: impl FnOnce(&[u8]) -> Option<Reading>) -> Option<Reading> {
    let stamp = fs::metadata(path).ok().and_then(|meta| Some((meta.len(), meta.modified().ok()?)));
    let known = CACHE.with_borrow(|cache| {
        cache.iter().find(|(known, ..)| known == path).filter(|(_, old, _)| *old == stamp).map(|(.., reading)| reading.clone())
    });
    if let Some(reading) = known {
        return reading;
    }
    let reading = stamp.and_then(|_| fs::read(path).ok()).and_then(|bytes| parse(&bytes));
    CACHE.with_borrow_mut(|cache| {
        cache.retain(|(known, ..)| known != path);
        cache.push((path.to_owned(), stamp, reading.clone()));
    });
    reading
}

/// Newest sample and the organization it belongs to.
fn newest_sample(data: &Value) -> Option<(Snapshot, Option<String>)> {
    let (time, sample) = data
        .get("samples")?
        .as_array()?
        .iter()
        .filter_map(|sample| {
            let time = sample.get("t")?.as_i64().filter(|ms| (1..253_402_300_800_000).contains(ms))?;
            sample.get("u").filter(|usage| usage.is_object())?;
            Some((time, sample))
        })
        .max_by_key(|(time, _)| *time)?;
    let usage = &sample["u"];
    let org = sample.get("org").and_then(Value::as_str).map(str::to_owned);
    // The newest sample counts even when the account no longer reports limits.
    let limits = [("fh", "5 h"), ("sd", WEEKLY)]
        .into_iter()
        .filter_map(|(key, name)| {
            let used = usage.get(key)?.as_f64().filter(|used| used.is_finite() && *used >= 0.0)?;
            Some(Limit { name: name.to_owned(), used: used.min(100.0), reset: None })
        })
        .collect();
    Some((Snapshot { time, limits, cached: false, claude_desktop: true }, org))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn newest_desktop_sample_wins() {
        let data = json!({"samples": [
            {"t": 1794664646338i64, "u": {"sd": 94, "fh": 12}},
            {"t": 1794741702904i64, "org": "eca4518b-7e73-4d9a-b1a9-afc9f0b99a45", "u": {"sd": 160.5}},
            {"t": "bad", "u": {"sd": 1}},
            {"t": 1794664646339i64, "u": {"sd": 3}}]});
        let (snapshot, org) = newest_sample(&data).unwrap();
        assert_eq!(org.as_deref(), Some("eca4518b-7e73-4d9a-b1a9-afc9f0b99a45"));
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
