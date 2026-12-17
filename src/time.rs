//! Small date helpers on top of the Windows time functions.

use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime};

const EPOCH: i64 = 11_644_473_600_000;

fn to_filetime(ms: i64) -> FILETIME {
    let ticks = ((ms + EPOCH) * 10_000) as u64;
    FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 }
}

fn from_filetime(time: &FILETIME) -> i64 {
    (((time.dwHighDateTime as u64) << 32 | time.dwLowDateTime as u64) / 10_000) as i64 - EPOCH
}

/// Current time in Unix milliseconds.
pub fn now() -> i64 {
    let mut time = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    unsafe { GetSystemTimeAsFileTime(&mut time) };
    from_filetime(&time)
}

fn local(ms: i64) -> SYSTEMTIME {
    unsafe {
        let (mut utc, mut local): (SYSTEMTIME, SYSTEMTIME) = (std::mem::zeroed(), std::mem::zeroed());
        FileTimeToSystemTime(&to_filetime(ms), &mut utc);
        if SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) == 0 {
            return utc;
        }
        local
    }
}

/// `dd.MM HH:mm` in local time.
pub fn short_local(ms: i64) -> String {
    let t = local(ms);
    format!("{:02}.{:02} {:02}:{:02}", t.wDay, t.wMonth, t.wHour, t.wMinute)
}

/// Local calendar day `days` before `ms`, as (year, month, day).
pub fn local_day(ms: i64, days: i64) -> (u16, u16, u16) {
    let mut t = local(ms);
    // Noon keeps the day stable across daylight saving changes.
    t.wHour = 12;
    unsafe {
        let mut file = std::mem::zeroed();
        SystemTimeToFileTime(&t, &mut file);
        FileTimeToSystemTime(&to_filetime(from_filetime(&file) - days * 86_400_000), &mut t);
    }
    (t.wYear, t.wMonth, t.wDay)
}

/// ISO 8601 with the local offset.
pub fn iso_local(ms: i64) -> String {
    let t = local(ms);
    let offset = unsafe {
        let mut file = std::mem::zeroed();
        SystemTimeToFileTime(&t, &mut file);
        (from_filetime(&file) - ms.div_euclid(1) + 30_000).div_euclid(60_000)
    };
    let (sign, minutes) = if offset < 0 { ('-', -offset) } else { ('+', offset) };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}{sign}{:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds, minutes / 60, minutes % 60
    )
}

/// Parses `2026-12-19T14:00:00[.fraction][Z|+01:00]`; a missing offset means UTC.
pub fn parse_iso(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 19 || !text.is_ascii() {
        return None;
    }
    let number = |from: usize, to: usize| text.get(from..to)?.parse::<u16>().ok();
    if bytes[4] != b'-' || bytes[7] != b'-' || !matches!(bytes[10], b'T' | b't' | b' ') || bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    let parts = SYSTEMTIME {
        wYear: number(0, 4)?,
        wMonth: number(5, 7)?,
        wDayOfWeek: 0,
        wDay: number(8, 10)?,
        wHour: number(11, 13)?,
        wMinute: number(14, 16)?,
        wSecond: number(17, 19)?,
        wMilliseconds: 0,
    };
    let mut file = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    if unsafe { SystemTimeToFileTime(&parts, &mut file) } == 0 {
        return None;
    }
    let mut ms = from_filetime(&file);
    let mut rest = &text[19..];
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        ms += format!("{:0<3.3}", &fraction[..digits]).parse::<i64>().ok()?;
        rest = &fraction[digits..];
    }
    match rest.as_bytes() {
        [] | [b'Z'] | [b'z'] => Some(ms),
        [sign @ (b'+' | b'-'), ..] if rest.len() == 6 => {
            let minutes = rest[1..3].parse::<i64>().ok()? * 60 + rest[4..6].parse::<i64>().ok()?;
            Some(if *sign == b'+' { ms - minutes * 60_000 } else { ms + minutes * 60_000 })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_forms() {
        assert_eq!(parse_iso("2026-12-19T14:00:00Z"), Some(1_797_688_800_000));
        assert_eq!(parse_iso("2026-12-19T14:00:00.123456+00:00"), Some(1_797_688_800_123));
        assert_eq!(parse_iso("2026-12-19T15:00:00.5+01:00"), Some(1_797_688_800_500));
        assert_eq!(parse_iso("2026-13-19T15:00:00Z"), None);
        assert_eq!(parse_iso("nonsense"), None);
    }

    #[test]
    fn iso_round_trip() {
        for ms in [1_797_688_800_123, 1_783_000_000_000] {
            assert_eq!(parse_iso(&iso_local(ms)), Some(ms));
        }
    }
}
