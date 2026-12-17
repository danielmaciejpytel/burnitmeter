<p align="center">
  <img src="docs/media/icon.png" alt="Ikona AI Informer: pomarańczowy pasek Claude i zielony pasek Codexa" width="128">
</p>

<h1 align="center">AI Informer</h1>

<p align="center"><b>Limity Claude i Codexa obok zegara.</b><br>
Mała aplikacja zasobnika Windows, która pokazuje, ile zostało z planów Claude i Codex.</p>

<p align="center">
  <img src="https://img.shields.io/badge/Windows-11-FFA573?style=for-the-badge&labelColor=2B2B2B" alt="Windows 11">
  <img src="https://img.shields.io/badge/Rust-Win32-5DDDBB?style=for-the-badge&labelColor=2B2B2B" alt="Rust, Win32">
  <img src="https://img.shields.io/badge/wersja-1.0.0-FFA573?style=for-the-badge&labelColor=2B2B2B" alt="Wersja 1.0.0">
  <img src="https://img.shields.io/badge/licencja-MIT-5DDDBB?style=for-the-badge&labelColor=2B2B2B" alt="Licencja MIT">
</p>

<p align="center">
  <b>Polski</b> · <a href="README.md">English</a> ·
  <a href="#szybki-start">Szybki start</a> ·
  <a href="#funkcje">Funkcje</a> ·
  <a href="#zużycie-zasobów">Zużycie zasobów</a> ·
  <a href="#prywatność">Prywatność</a> ·
  <a href="#dla-programistów">Dla programistów</a>
</p>

<p align="center">
  <img src="docs/media/menu.png" alt="Menu zasobnika z otwartym podmenu Codexa: limit 5 godzin, limit 7 dni i czas odczytu" width="568">
</p>

<p align="center">
  <img src="docs/media/hint.png" alt="Dymek nad ikoną: Claude Code 55% wolne, Codex 0% wolne" width="321">
</p>

Obrazy pokazują prawdziwy interfejs z przykładowymi danymi. Interfejs jest po polsku.

## Szybki start

Nie ma jeszcze gotowej paczki, więc program buduje się ze źródeł. Potrzebne są [Rust](https://rustup.rs) dla
`x86_64-pc-windows-msvc`, narzędzia C++ z Visual Studio i Windows SDK.

```powershell
git clone https://github.com/danielmaciejpytel/ai-informer.git
cd ai-informer
cargo build --release
```

1. Skopiuj `target\release\ai_informer.exe` do osobnego folderu i tam go uruchom.
2. Kliknij ikonę w zasobniku i wybierz **Połącz konto Claude**.
3. Zaloguj się i zamknij okno. Dalej odczyt działa w tle.

Codex nie wymaga konfiguracji: aplikacja korzysta z zainstalowanego Codexa i jego logowania.

## Funkcje

- **Ikona z dwoma paskami** — po lewej Claude (limit 7 dni), po prawej Codex (najmniejszy wolny limit). Szary oznacza brak aktualnych danych.
- **Menu i dymek** — wolny procent każdego limitu, czas resetu oraz czas i źródło odczytu.
- **Odczyt na żywo** — Claude co 15 sekund, Codex co minutę.
- **Dane zapasowe** — pasek stanu Claude Code, historia Claude Desktop i pliki sesji Codexa.
- **Przerwa, gdy nikt nie patrzy** — odczyty stoją przy zablokowanej sesji lub wyłączonym ekranie, a po powrocie ruszają od razu.

| Argument | Działanie |
|---|---|
| `--connect-claude` | start z otwartym oknem logowania |
| `--claude-status` | polecenie paska stanu Claude Code: zapisuje limity podane na wejściu, nic nie wypisuje |
| `--check` | jeden odczyt bez strony konta, zapisany do `data\check.json` |

`AI_LIMITS_CODEX` może wskazać inny plik `codex.exe`, a `CODEX_HOME` inny folder Codexa.

## Zużycie zasobów

AI Informer to napisana od nowa w Rust wersja wcześniejszej aplikacji C# / WinForms o tym samym wyglądzie. Obie były
zalogowane na to samo konto i czytały je co 15 sekund. Całe drzewa procesów, jeden komputer:

| | Wersja C# | AI Informer |
|---|---|---|
| Pamięć prywatna | 472 MB | 94 MB |
| Procesy | 7 | 5 |
| Czas CPU przez 10 minut | 1,59 s | 0,73 s |

Największa różnica wynika z ukrytego widoku przeglądarki. Zostaje on na małej stronie tekstowej claude.ai, zamiast trzymać
załadowaną całą aplikację internetową. Czas CPU nie obejmuje krótkich uruchomień Codexa, około jednego na minutę w obu aplikacjach.

## Prywatność

- Logujesz się na stronie claude.ai, w oknie WebView2. Aplikacja nie odczytuje hasła ani ciasteczka logowania. Na stronie sprawdza tylko, która organizacja jest aktywna.
- Aplikacja nie ma serwera ani telemetrii. Łączy się z claude.ai i z lokalnym Codexem.
- Wszystko, co zapisuje, zostaje w folderze `data` obok programu. `data\web_profile` zawiera Twoje logowanie Claude, więc nie udostępniaj go.

Odczyt Claude używa tego samego wewnętrznego adresu co strona użycia na claude.ai. To nie jest publiczne API i może się zmienić.

## Dla programistów

```powershell
cargo test
cargo build --release --features preview
```

Wersja `preview` rysuje interfejs z przykładowymi danymi i zapisuje obrazy (`src\preview.rs`).

Interfejs to czyste Win32 przez `windows-sys`, bez biblioteki UI. W `src\webview.rs` jest kilka wywołań WebView2, których
używa aplikacja. Potrzebny WebView2 Runtime jest częścią Windows 11.

## Licencja i autorzy bibliotek

AI Informer jest dostępny na [licencji MIT](LICENSE). Korzysta z `windows-sys` i `serde_json` (MIT / Apache-2.0) oraz
z modułu ładującego Microsoft WebView2 ([licencja](vendor/webview2/LICENSE.txt)).

To niezależny projekt, niezwiązany z Anthropic ani OpenAI.
