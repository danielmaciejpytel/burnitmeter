<p align="center">
  <img src="docs/media/icon.png" alt="Burnitmeter tray icon: an orange Claude bar and a green Codex bar" width="128">
</p>

<h1 align="center">Burnitmeter</h1>

<p align="center"><b>Claude and Codex limits, next to the clock.</b><br>
A small Windows tray app that shows how much of your Claude and Codex plans is left.</p>

<p align="center">
  <img src="https://img.shields.io/badge/Windows-11-FFA573?style=for-the-badge&labelColor=2B2B2B" alt="Windows 11">
  <img src="https://img.shields.io/badge/Rust-Win32-5DDDBB?style=for-the-badge&labelColor=2B2B2B" alt="Rust, Win32">
  <img src="https://img.shields.io/badge/version-1.1.0-FFA573?style=for-the-badge&labelColor=2B2B2B" alt="Version 1.1.0">
  <img src="https://img.shields.io/badge/license-MIT-5DDDBB?style=for-the-badge&labelColor=2B2B2B" alt="License MIT">
</p>

<p align="center">
  <a href="README.pl.md">Polski</a> · <b>English</b> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#features">Features</a> ·
  <a href="#resource-use">Resource use</a> ·
  <a href="#privacy">Privacy</a> ·
  <a href="#for-developers">For developers</a>
</p>

<p align="center">
  <img src="docs/media/menu.png" alt="Tray menu with the Codex submenu open: 5-hour limit, 7-day limit and the time of the reading" width="568">
</p>

<p align="center">
  <img src="docs/media/hint.png" alt="Hint above the icon: Claude Code 55% free, Codex 0% free" width="321">
</p>

The pictures show the real interface with sample data. The interface is in Polish.

## Quick start

1. Download `burnitmeter-1.1.0-windows-x64.zip` from [Releases](https://github.com/danielmaciejpytel/burnitmeter/releases/latest).
2. Unpack the whole `Burnitmeter` folder to a permanent place, because the program keeps its data next to itself.
3. Start `Burnitmeter.exe`.
4. Click the tray icon and choose **Połącz konto Claude** (connect the Claude account).
5. Sign in, then close the window. Readings continue in the background.

Windows places new icons under the `^` arrow; drag the icon to the taskbar to keep it visible. The program is not
digitally signed, so Windows may show a warning at the first start. Codex needs no setup: the app uses the installed
Codex and its sign-in.

To start it with Windows, put a shortcut to `Burnitmeter.exe` in the folder that opens with `Win+R` → `shell:startup`.

## Features

- **Icon with two bars** — Claude on the left (7-day limit), Codex on the right (its lowest remaining limit). Gray means there is no current data.
- **Menu and hint** — the remaining percentage of each limit, its reset time, and the time and source of the reading.
- **Smart Adaptive readings** — Claude every minute while you use it or the value moves, every 5 minutes otherwise; Codex every minute. The browser runs only for the 2 seconds of a reading.
- **Fallback data** — the Claude Code status line, the Claude Desktop history and Codex session files.
- **Pause when nobody is looking** — readings stop while the session is locked or the display is off, and resume at once.

| Argument | Effect |
|---|---|
| `--connect-claude` | starts with the sign-in window open |
| `--live` | keeps the hidden browser open and reads Claude every 15 seconds (more memory, less CPU) |
| `--claude-status` | Claude Code status line command: stores the limits passed on standard input, prints nothing |
| `--check` | one reading without the account page, saved to `data\check.json` |

`BURNITMETER_CODEX` can point to another `codex.exe`, and `CODEX_HOME` to another Codex folder.

## Resource use

Burnitmeter is a Rust rewrite of an earlier C# / WinForms app with the same look. Whole process trees, one computer,
signed in to the same account:

| | C# version | `--live` (15 s) | Smart Adaptive (standard) |
|---|---|---|---|
| Private memory, median | 472 MB | 90 MB | 6 MB |
| Processes between readings | 7 | 5 | 1 |
| CPU time in 10 minutes | 1.59 s | 0.4–0.7 s | 2.4–4.4 s |

Smart Adaptive starts the browser only for a reading and closes it about 2 seconds later, so memory stays low; each
start costs about 0.7 s of CPU. `--live` keeps one hidden view on a tiny text page of claude.ai. CPU time does not
include the short Codex runs, about one per minute in every version.

## Privacy

- You sign in on the claude.ai page itself, in a WebView2 window. The app does not read your password or sign-in cookie. Inside the page it only looks up which organization is active.
- The app has no server and no telemetry. It talks to claude.ai and to your local Codex.
- Everything it writes stays in the `data` folder next to the program. `data\web_profile` holds your Claude sign-in, so do not share it.

The Claude reading uses the same internal address as the claude.ai usage page. It is not a public API and may change.

## For developers

Building from source needs [Rust](https://rustup.rs) for `x86_64-pc-windows-msvc`, the Visual Studio C++ tools and the
Windows SDK. The result is `target\release\burnitmeter.exe`.

```powershell
git clone https://github.com/danielmaciejpytel/burnitmeter.git
cd burnitmeter
cargo test
cargo build --release
```

`cargo build --release --features preview` makes a development build that draws the interface with sample
data and saves the pictures (`src\preview.rs`).

The interface is plain Win32 through `windows-sys`, without a UI library. `src\webview.rs` holds the few WebView2 calls
the app makes. The WebView2 Runtime it needs is part of Windows 11.

## Contributing

Report bugs and ideas in [Issues](https://github.com/danielmaciejpytel/burnitmeter/issues). Pull requests are welcome; GitHub runs
the tests and the release build for each one. Never attach the `data` folder, because it holds your Claude sign-in.

## License and credits

Burnitmeter is available under the [MIT License](LICENSE). Licenses of the libraries it contains
are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

This is an independent project, not affiliated with Anthropic or OpenAI.
