<p align="center">
  <img src="docs/media/icon.png" alt="Ikona Burnitmeter: pomarańczowy pasek Claude i zielony pasek Codexa" width="128">
</p>

<h1 align="center">Burnitmeter</h1>

<p align="center"><b>Limity Claude i Codexa obok zegara.</b><br>
Mała aplikacja zasobnika Windows, która pokazuje, ile zostało z planów Claude i Codex.</p>

<p align="center">
  <img src="https://img.shields.io/badge/Windows-11-FFA573?style=for-the-badge&labelColor=2B2B2B" alt="Windows 11">
  <img src="https://img.shields.io/badge/Rust-Win32-5DDDBB?style=for-the-badge&labelColor=2B2B2B" alt="Rust, Win32">
  <img src="https://img.shields.io/badge/wersja-1.1.0-FFA573?style=for-the-badge&labelColor=2B2B2B" alt="Wersja 1.1.0">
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

1. Pobierz `burnitmeter-1.1.0-windows-x64.zip` z [Releases](https://github.com/danielmaciejpytel/burnitmeter/releases/latest).
2. Rozpakuj cały folder `Burnitmeter` w stałe miejsce, bo program trzyma dane obok siebie.
3. Uruchom `Burnitmeter.exe`.
4. Kliknij ikonę w zasobniku i wybierz **Połącz konto Claude**.
5. Zaloguj się i zamknij okno. Dalej odczyt działa w tle.

Windows umieszcza nowe ikony pod strzałką `^`; przeciągnij ikonę na pasek zadań, żeby była widoczna. Program nie ma
podpisu cyfrowego, więc przy pierwszym uruchomieniu Windows może pokazać ostrzeżenie. Codex nie wymaga konfiguracji:
aplikacja korzysta z zainstalowanego Codexa i jego logowania.

Aby uruchamiał się z Windows, umieść skrót do `Burnitmeter.exe` w folderze, który otwiera `Win+R` → `shell:startup`.

## Funkcje

- **Ikona z dwoma paskami** — po lewej Claude (limit 7 dni), po prawej Codex (najmniejszy wolny limit). Szary oznacza brak aktualnych danych.
- **Menu i dymek** — wolny procent każdego limitu, czas resetu oraz czas i źródło odczytu.
- **Odczyt Smart Adaptive** — Claude co minutę, gdy go używasz lub wartość się zmienia, w innym razie co 5 minut; Codex co minutę. Przeglądarka działa tylko przez 2 sekundy odczytu.
- **Dane zapasowe** — pasek stanu Claude Code, historia Claude Desktop i pliki sesji Codexa.
- **Przerwa, gdy nikt nie patrzy** — odczyty stoją przy zablokowanej sesji lub wyłączonym ekranie, a po powrocie ruszają od razu.

| Argument | Działanie |
|---|---|
| `--connect-claude` | start z otwartym oknem logowania |
| `--live` | trzyma ukrytą przeglądarkę i czyta Claude co 15 sekund (więcej pamięci, mniej CPU) |
| `--claude-status` | polecenie paska stanu Claude Code: zapisuje limity podane na wejściu, nic nie wypisuje |
| `--check` | jeden odczyt bez strony konta, zapisany do `data\check.json` |

`BURNITMETER_CODEX` może wskazać inny plik `codex.exe`, a `CODEX_HOME` inny folder Codexa.

## Zużycie zasobów

Burnitmeter to napisana od nowa w Rust wersja wcześniejszej aplikacji C# / WinForms o tym samym wyglądzie. Całe drzewa
procesów, jeden komputer, to samo zalogowane konto:

| | Wersja C# | `--live` (15 s) | Smart Adaptive (standard) |
|---|---|---|---|
| Pamięć prywatna, mediana | 472 MB | 90 MB | 6 MB |
| Procesy między odczytami | 7 | 5 | 1 |
| Czas CPU przez 10 minut | 1,59 s | 0,4–0,7 s | 2,4–4,4 s |

Smart Adaptive uruchamia przeglądarkę tylko na odczyt i zamyka ją po około 2 sekundach, więc pamięć zostaje niska;
każde uruchomienie kosztuje około 0,7 s CPU. `--live` trzyma jeden ukryty widok na małej stronie tekstowej claude.ai.
Czas CPU nie obejmuje krótkich uruchomień Codexa, około jednego na minutę w każdej wersji.

## Prywatność

- Logujesz się na stronie claude.ai, w oknie WebView2. Aplikacja nie odczytuje hasła ani ciasteczka logowania. Na stronie sprawdza tylko, która organizacja jest aktywna.
- Aplikacja nie ma serwera ani telemetrii. Łączy się z claude.ai i z lokalnym Codexem.
- Wszystko, co zapisuje, zostaje w folderze `data` obok programu. `data\web_profile` zawiera Twoje logowanie Claude, więc nie udostępniaj go.

Odczyt Claude używa tego samego wewnętrznego adresu co strona użycia na claude.ai. To nie jest publiczne API i może się zmienić.

## Dla programistów

Do budowania ze źródeł potrzebne są [Rust](https://rustup.rs) dla `x86_64-pc-windows-msvc`, narzędzia C++ z Visual Studio
i Windows SDK. Wynik to `target\release\burnitmeter.exe`.

```powershell
git clone https://github.com/danielmaciejpytel/burnitmeter.git
cd burnitmeter
cargo test
cargo build --release
```

`cargo build --release --features preview` tworzy wersję deweloperską, która rysuje interfejs z przykładowymi danymi i zapisuje obrazy (`src\preview.rs`).

Interfejs to czyste Win32 przez `windows-sys`, bez biblioteki UI. W `src\webview.rs` jest kilka wywołań WebView2, których
używa aplikacja. Potrzebny WebView2 Runtime jest częścią Windows 11.

## Współpraca

Błędy i pomysły zgłaszaj w [Issues](https://github.com/danielmaciejpytel/burnitmeter/issues). Pull requesty są mile widziane; GitHub
uruchamia dla każdego testy i budowanie wydania. Nigdy nie dołączaj folderu `data`, bo zawiera Twoje logowanie Claude.

## Licencja i autorzy bibliotek

Burnitmeter jest dostępny na [licencji MIT](LICENSE). Licencje zawartych bibliotek są w
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

To niezależny projekt, niezwiązany z Anthropic ani OpenAI.
