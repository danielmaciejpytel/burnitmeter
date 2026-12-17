//! Codex limits: a live reading from a short `codex app-server` run, or the
//! newest value found in local session files when the live reading fails.

use crate::limits::{window, Limit, Snapshot};
use crate::{paths, time, wide};
use serde_json::Value;
use std::cmp::Reverse;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle, process::CommandExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::SystemTime;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

/// Longest time one live reading may take; the tray ends it afterwards.
pub const TIMEOUT_MS: u32 = 25_000;

#[derive(Default)]
pub struct Reading {
    pub snapshot: Option<Snapshot>,
    /// Empty after a successful live reading.
    pub error: String,
    pub executable: Option<PathBuf>,
}

enum Failure {
    /// Windows could not start the program.
    Start(io::Error),
    Read(&'static str),
    NoLimits,
}

/// Kills the Codex process tree when closed, also when this application ends.
struct Job(HANDLE);
unsafe impl Send for Job {}
static RUNNING: Mutex<Option<Job>> = Mutex::new(None);

impl Job {
    fn new() -> Self {
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            );
            Self(job)
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// Ends a live reading in progress. Its pipe closes, so `read` returns soon after.
pub fn cancel() {
    RUNNING.lock().unwrap().take();
}

pub fn read() -> Reading {
    let executable = find_executable();
    let error = match read_live(executable.as_deref()) {
        Ok(limits) => {
            let snapshot = Snapshot { time: time::now(), limits, cached: false, claude_desktop: false };
            return Reading { snapshot: Some(snapshot), error: String::new(), executable };
        }
        Err(Failure::Start(error)) => {
            let code = error.raw_os_error().unwrap_or(0);
            let text = error.to_string();
            let text = text.split(" (os error").next().unwrap_or_default();
            format!("Windows nie uruchomił Codexa (kod {code}). {text}")
        }
        Err(Failure::Read(reason)) => format!("Błąd odczytu Codexa ({reason})."),
        Err(Failure::NoLimits) => "Serwer Codex nie zwrócił limitów.".to_owned(),
    };
    Reading { snapshot: read_sessions(), error, executable }
}

fn read_live(executable: Option<&Path>) -> Result<Vec<Limit>, Failure> {
    let mut child = Command::new(executable.unwrap_or(Path::new("codex.exe")))
        .args(["app-server", "--listen", "stdio://"])
        .current_dir(paths::data().parent().unwrap_or(Path::new(".")))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(Failure::Start)?;
    let job = Job::new();
    unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle()) };
    *RUNNING.lock().unwrap() = Some(job);

    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let result = exchange(&mut input, &mut output);

    drop(input);
    let finished = RUNNING.lock().unwrap().take().is_some();
    let _ = child.kill();
    let _ = child.wait();
    if finished { result } else { Err(Failure::Read("przekroczony czas")) }
}

fn exchange(input: &mut impl Write, output: &mut impl BufRead) -> Result<Vec<Limit>, Failure> {
    let mut send = |line: &str| input.write_all(line.as_bytes()).map_err(|_| Failure::Read("przerwane połączenie"));
    send(concat!(
        r#"{"id":1,"method":"initialize","params":{"clientInfo":{"name":"burnitmeter","title":"Burnitmeter","version":""#,
        env!("CARGO_PKG_VERSION"),
        "\"}}}\n"
    ))?;
    if response(output, 1)?.get("result").is_none() {
        return Err(Failure::NoLimits);
    }
    send("{\"method\":\"initialized\"}\n{\"id\":2,\"method\":\"account/rateLimits/read\"}\n")?;
    let response = response(output, 2)?;
    let limits = response.pointer("/result/rateLimits").map(|rate| windows(rate, true)).unwrap_or_default();
    if limits.is_empty() { Err(Failure::NoLimits) } else { Ok(limits) }
}

fn response(output: &mut impl BufRead, id: i64) -> Result<Value, Failure> {
    let mut line = String::new();
    loop {
        line.clear();
        match output.read_line(&mut line) {
            Ok(0) | Err(_) => return Err(Failure::Read("przerwane połączenie")),
            Ok(_) => {}
        }
        let value: Value = serde_json::from_str(&line).map_err(|_| Failure::Read("nieprawidłowa odpowiedź"))?;
        if value.get("id").and_then(Value::as_i64) == Some(id) {
            return Ok(value);
        }
    }
}

fn windows(rate: &Value, live: bool) -> Vec<Limit> {
    let (minutes_key, used_key, reset_key) = if live {
        ("windowDurationMins", "usedPercent", "resetsAt")
    } else {
        ("window_minutes", "used_percent", "resets_at")
    };
    [("primary", "Limit główny"), ("secondary", "Limit dodatkowy")]
        .into_iter()
        .filter_map(|(key, fallback)| {
            let minutes = rate.get(key)?.get(minutes_key).and_then(Value::as_i64).filter(|minutes| *minutes > 0);
            let name = match minutes {
                Some(minutes) if minutes % 1440 == 0 => format!("{} dni", minutes / 1440),
                Some(minutes) if minutes % 60 == 0 => format!("{} h", minutes / 60),
                Some(minutes) => format!("{minutes} min"),
                None => fallback.to_owned(),
            };
            window(rate, key, &name, used_key, reset_key)
        })
        .collect()
}

// ---------------------------------------------------------------- executable

fn find_executable() -> Option<PathBuf> {
    let file = |path: PathBuf| path.is_file().then_some(path);
    std::env::var_os("BURNITMETER_CODEX")
        .or_else(|| std::env::var_os("AI_LIMITS_CODEX"))
        .map(PathBuf::from)
        .and_then(file)
        // The registered package is accessible even when listing WindowsApps is denied.
        .or_else(registered_package)
        .or_else(installed_package)
        .or_else(|| file(paths::home().join(r"AppData\Local\OpenAI\Codex\bin\codex.exe")))
        .or_else(|| std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join("codex.exe")).find(|path| path.is_file()))
}

/// Version in a package name such as `OpenAI.Codex_26.1212.5555.0_x64__2p2nqsd0c76g0`.
fn package_version(name: &str) -> Vec<u32> {
    name.split('_').nth(1).unwrap_or_default().split('.').filter_map(|part| part.parse().ok()).collect()
}

fn newest_package(mut packages: Vec<(String, PathBuf)>) -> Option<PathBuf> {
    packages.sort_by_key(|(name, _)| Reverse(package_version(name)));
    packages.into_iter().map(|(_, root)| root.join(r"app\resources\codex.exe")).find(|path| path.is_file())
}

fn is_codex_package(name: &str) -> bool {
    name.get(..13).is_some_and(|start| start.eq_ignore_ascii_case("OpenAI.Codex_"))
}

fn registered_package() -> Option<PathBuf> {
    const REPOSITORY: &str =
        r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
    let mut packages = Vec::new();
    unsafe {
        let mut repository: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, wide(REPOSITORY).as_ptr(), 0, KEY_READ, &mut repository) != 0 {
            return None;
        }
        for index in 0.. {
            let mut name = [0u16; 256];
            let mut length = name.len() as u32;
            let status = RegEnumKeyExW(
                repository, index, name.as_mut_ptr(), &mut length,
                std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(),
            );
            if status != 0 {
                break;
            }
            let text = String::from_utf16_lossy(&name[..length as usize]);
            if !is_codex_package(&text) {
                continue;
            }
            let mut root = [0u16; 1024];
            let mut bytes = size_of_val(&root) as u32;
            let status = RegGetValueW(
                repository, name.as_ptr(), wide("PackageRootFolder").as_ptr(), RRF_RT_REG_SZ,
                std::ptr::null_mut(), root.as_mut_ptr().cast(), &mut bytes,
            );
            if status == 0 {
                let end = root.iter().position(|unit| *unit == 0).unwrap_or(root.len());
                packages.push((text, String::from_utf16_lossy(&root[..end]).into()));
            }
        }
        RegCloseKey(repository);
    }
    newest_package(packages)
}

fn installed_package() -> Option<PathBuf> {
    let root = PathBuf::from(std::env::var_os("ProgramFiles")?).join("WindowsApps");
    let packages = fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry.path()))
        .filter(|(name, _)| is_codex_package(name) && name.contains("_x64__"))
        .collect();
    newest_package(packages)
}

// ------------------------------------------------------------- session files

const TAIL: u64 = 2 * 1024 * 1024;

/// Newest limits written to session files during the last seven days.
fn read_sessions() -> Option<Snapshot> {
    let root = std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| paths::home().join(".codex"));
    let now = time::now();
    (0..7).find_map(|day| {
        let (year, month, date) = time::local_day(now, day);
        newest_in(&root.join(format!(r"sessions\{year:04}\{month:02}\{date:02}")))
    })
}

fn newest_in(directory: &Path) -> Option<Snapshot> {
    let mut files: Vec<(SystemTime, PathBuf)> = fs::read_dir(directory)
        .ok()?
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            name.starts_with("rollout-") && name.ends_with(".jsonl")
        })
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    files.sort_by_key(|(modified, _)| Reverse(*modified));

    let mut latest: Option<Snapshot> = None;
    for (modified, path) in files.into_iter().take(12) {
        // A file last written before the best reading cannot hold a newer one.
        let modified = modified.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |age| age.as_millis() as i64);
        if latest.as_ref().is_some_and(|latest| modified < latest.time) {
            break;
        }
        if let Some(found) = read_tail(&path).ok().and_then(|tail| newest_row(&tail)) {
            if latest.as_ref().is_none_or(|latest| found.time > latest.time) {
                latest = Some(found);
            }
        }
    }
    latest
}

/// Last two megabytes of a file, starting at a full line.
fn read_tail(path: &Path) -> io::Result<Vec<u8>> {
    const SHARE_ALL: u32 = 7;
    let mut file: File = fs::OpenOptions::new().read(true).share_mode(SHARE_ALL).open(path)?;
    let start = file.metadata()?.len().saturating_sub(TAIL);
    file.seek(SeekFrom::Start(start))?;
    let mut tail = Vec::new();
    file.take(TAIL).read_to_end(&mut tail)?;
    if start > 0 {
        let line = tail.iter().position(|byte| *byte == b'\n').map_or(tail.len(), |index| index + 1);
        tail.drain(..line);
    }
    Ok(tail)
}

/// Rows are appended in time order, so the search starts at the end.
fn newest_row(tail: &[u8]) -> Option<Snapshot> {
    tail.rsplit(|byte| *byte == b'\n').find_map(|line| {
        let text = std::str::from_utf8(line).ok()?;
        if !text.contains("\"rate_limits\"") || !text.contains("\"token_count\"") {
            return None;
        }
        let row: Value = serde_json::from_str(text).ok()?;
        let rate = row.pointer("/payload/rate_limits")?;
        if rate.get("limit_id")?.as_str()? != "codex" {
            return None;
        }
        let time = time::parse_iso(row.get("timestamp")?.as_str()?)?;
        let limits = windows(rate, false);
        (!limits.is_empty()).then_some(Snapshot { time, limits, cached: true, claude_desktop: false })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: &str = r#"{"timestamp":"2026-12-13T10:00:00.000Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{"limit_id":"codex","primary":{"used_percent":12.0,"window_minutes":300,"resets_at":1797525484},"secondary":{"used_percent":40.0,"window_minutes":10080}}}}"#;

    #[test]
    fn live_exchange() {
        let mut sent = Vec::new();
        let answer = "{\"method\":\"note\"}\n{\"id\":1,\"result\":{}}\n{\"id\":2,\"result\":{\"rateLimits\":{\"primary\":{\"usedPercent\":7,\"windowDurationMins\":90,\"resetsAt\":1797525484},\"secondary\":null}}}\n";
        let Ok(limits) = exchange(&mut sent, &mut answer.as_bytes()) else { panic!() };
        assert_eq!(limits, [Limit { name: "90 min".into(), used: 7.0, reset: Some(1797525484) }]);
        assert_eq!(String::from_utf8(sent).unwrap().lines().count(), 3);
        assert!(matches!(exchange(&mut Vec::new(), &mut "{\"id\":1,\"error\":{}}\n".as_bytes()), Err(Failure::NoLimits)));
        assert!(matches!(exchange(&mut Vec::new(), &mut "".as_bytes()), Err(Failure::Read(_))));
    }

    #[test]
    fn newest_session_row() {
        let text = format!("{}\n{ROW}\nnot json \"rate_limits\" \"token_count\"\n", ROW.replace("12.0", "1.0"));
        let snapshot = newest_row(text.as_bytes()).unwrap();
        assert!(snapshot.cached);
        assert_eq!(snapshot.limits[0], Limit { name: "5 h".into(), used: 12.0, reset: Some(1797525484) });
        assert_eq!(snapshot.limits[1].name, "7 dni");
        assert!(newest_row(ROW.replace("\"codex\"", "\"other\"").as_bytes()).is_none());
    }

    #[test]
    fn package_versions_sort_numerically() {
        assert!(package_version("OpenAI.Codex_26.1212.5555.0_x64__x") > package_version("OpenAI.Codex_26.999.9999.0_x64__x"));
    }
}
