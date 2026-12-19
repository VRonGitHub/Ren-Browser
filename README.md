<div align="center">

<img src="assets/ren.svg" width="128" alt="Ren logo">

# Ren

**A lightweight browser for Windows, written in Rust from the engine to the interface.**<br>
Servo renders the pages, and Ren's own Rust interface looks like Zen Browser: vertical tabs,
workspaces and a calm, rounded look.

<a href="#downloads">📦 Downloads</a> •
<a href="#highlights">⚡ Highlights</a> •
<a href="#showcase">✨ Showcase</a> •
<a href="#benchmarks">📊 Benchmarks</a> •
<a href="#quick-start">🛠️ Quick Start</a> •
<a href="#features">📋 Features</a> •
<a href="#extensions">🧩 Extensions</a> •
<a href="#architecture">🏗️ Architecture</a> •
<a href="#faq">❓ FAQ</a>

![Status](https://img.shields.io/badge/status-not%20usable%20yet%20%C2%B7%20paused-d73a49)
[![Release](https://img.shields.io/github/v/release/VRonGitHub/Ren-Browser?label=release&color=f74c00&include_prereleases)](https://github.com/VRonGitHub/Ren-Browser/releases)
[![Downloads](https://img.shields.io/github/downloads/VRonGitHub/Ren-Browser/total?color=3ba55c)](https://github.com/VRonGitHub/Ren-Browser/releases)
![Rust](https://img.shields.io/badge/rust-2024%20edition-dea584?logo=rust)
![Engine](https://img.shields.io/badge/engine-Servo%200.9-2b6cb0)
![UI](https://img.shields.io/badge/ui-egui%20%2F%20OpenGL-e67e22)
![Platform](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078d6)
[![License](https://img.shields.io/badge/license-MPL--2.0-f74c00)](LICENSE)

<img src="docs/screenshots/main.png" width="900" alt="Ren with its vertical tab sidebar, showing a web page in a rounded card">

</div>

> [!CAUTION]
> **Ren is not usable as a browser right now, and development is paused.** Servo, the engine
> underneath, can't play video (so YouTube doesn't work), many large sites don't load properly,
> and pages are slow. Ren will be updated at a later date.
>
> The 0.1.0 preview stays on the Releases page for anyone curious, but it isn't ready for
> everyday use. Ren isn't affiliated with Zen Browser, Mozilla or the Servo project.

<a id="downloads"></a>
## 📦 Downloads

Everything is on the [Releases](https://github.com/VRonGitHub/Ren-Browser/releases) page.
The preview there is for trying Ren out only: it isn't usable as an everyday browser yet (see
the note above).

### 🪟 Windows

Windows 10 (1903 or newer) or Windows 11, 64-bit. No administrator rights needed.

Download **`RenSetup-<version>.exe`** from
[Releases](https://github.com/VRonGitHub/Ren-Browser/releases/latest) and run it.

- The installer isn't code-signed, so SmartScreen may warn the first time: **More info → Run anyway**.
- Running a newer installer updates Ren in place, and your tabs, settings and extensions stay.
- To check your download against its `.sha256` file, in PowerShell:

  ```powershell
  (Get-FileHash -Algorithm SHA256 .\RenSetup-<version>.exe).Hash
  ```

<details>
<summary><b>💾 What the installer does</b></summary>

It installs for your Windows account only, without administrator rights, into
`%LOCALAPPDATA%\Programs\Ren`, with a Start menu shortcut, an optional desktop shortcut and an
entry in **Settings → Apps → Installed apps**. It brings the Visual C++ runtime files Ren needs,
so nothing else has to be installed first.

Uninstalling removes the program, its shortcuts and its Installed apps entry. Your tabs,
settings and extensions (in `%APPDATA%\Ren`) stay unless you tick **Also delete my settings,
extensions and browsing data**.

For scripts, these install and uninstall silently:

```powershell
RenSetup-<version>.exe /S [--dir <folder>] [--no-desktop] [--no-launch]
ren-uninstall.exe /S [--delete-data]
```

</details>

<a id="highlights"></a>
## ⚡ Highlights

- 🦀 **Rust all the way down:** the Servo engine, the interface (egui), the extension system and
  even the installer are Rust. No Electron, no Chromium, no Gecko.
- 🪶 **Light:** one process. Background tabs unload themselves when you haven't used them for a
  while, or when your PC runs low on memory.
- 🎨 **Looks like Zen:** a vertical tab sidebar with Essentials, pinned tabs and workspaces in
  their own colours, pages in a rounded card, and a compact mode that hides everything but the page.
- 🧩 **Extensions:** many Chrome and Firefox WebExtensions (Manifest V2 and V3) install straight
  from their `.xpi`, `.crx` or `.zip`. uBlock Origin Lite runs, blocking included.
- 🔒 **Private:** no telemetry and no accounts; Ren only connects to the sites you open.

<a id="showcase"></a>
## ✨ Showcase

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/ublock.png" alt="uBlock Origin Lite's popup open in Ren"><br><sub><b>Extensions:</b> uBlock Origin Lite blocks ads and trackers and opens its popup from the sidebar</sub></td>
    <td width="50%"><img src="docs/screenshots/compact.png" alt="Ren in compact mode with the sidebar floating over the page"><br><sub><b>Compact mode</b> (Ctrl + Alt + C): the page takes the whole window, and the sidebar slides in from the left edge</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/workspaces.png" alt="A second workspace with its own colour"><br><sub><b>Workspaces</b>, each with its own tabs, icon and colour</sub></td>
    <td><img src="docs/screenshots/command-bar.png" alt="The command bar"><br><sub><b>The command bar</b> (Ctrl + T): open a site, search, or jump to a tab</sub></td>
  </tr>
</table>

<a id="benchmarks"></a>
## 📊 Benchmarks

Measured with Ren 0.1.0 (release build) on Windows 11 with an Intel i5-8400 and 16 GB of RAM,
20 seconds after starting:

| | Ren |
| --- | --- |
| Processes | **1** |
| RAM, example.com, no extensions | **~140 MB** working set |
| RAM, example.com, uBlock Origin Lite installed | **~230 MB** working set |
| uBlock Origin Lite's six default filter lists, compiled | **5.6 MB** |
| Installer download | **~43 MB** |

Chromium- and Firefox-based browsers run several processes, even for a single tab. Compare
them yourself in Task Manager: Ren's sidebar shows its own memory use at the bottom (hover it
for details).

<a id="quick-start"></a>
## 🛠️ Quick Start (build from source)

Ren builds on Windows with a recent stable Rust (it is developed with 1.99) and the MSVC
toolchain (Rust's default there).

### Step 1 — Install the tools

Once, in PowerShell:

```powershell
winget install -e --id Rustlang.Rustup
winget install -e --id Git.Git
winget install -e --id LLVM.LLVM
winget install -e --id Kitware.CMake
winget install -e --id NASM.NASM
winget install -e --id Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

- [Rust](https://rustup.rs). Already have it? Run `rustup update`.
- [Git](https://git-scm.com), to get the code.
- [LLVM](https://llvm.org): Servo's build makes Rust bindings to SpiderMonkey and other C++
  code with libclang.
- [CMake](https://cmake.org) and [NASM](https://nasm.us), for some of the C libraries Servo
  uses (TLS, fonts, compression).
- The [Visual Studio C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)
  with the "Desktop development with C++" workload: Rust links with them and they compile the
  C and C++ parts.

Then open a new terminal, so it finds them.

### Step 2 — Get the code and run it

```powershell
git clone https://github.com/VRonGitHub/Ren-Browser.git
cd Ren-Browser
$env:LIBCLANG_PATH = "$env:ProgramFiles\LLVM\bin"
cargo run --release
```

The first build compiles several hundred crates and downloads a prebuilt SpiderMonkey: around 20
minutes on a 6-core Intel i5-8400, and several GB in `target`. Later builds only rebuild what
changed. The program ends up in `target\release\ren.exe`.

### Step 3 — Build the installer (optional)

`build-installer.cmd` builds everything in release mode and writes
`dist\RenSetup-<version>.exe` with its `.sha256`:

```powershell
.\build-installer.cmd
```

<details>
<summary><b>Good to know</b></summary>

- `cargo test --workspace` runs the extension system's tests (manifests, match patterns, the
  declarativeNetRequest engine, the API host and the JavaScript bridge; the bridge's tests need
  [Node.js](https://nodejs.org)).
- **Command line:** `ren.exe [url or file …]` opens them in new tabs.
  `--load-extension <path>[,<path>…]` installs or updates extensions at start (as in Chrome).
  `--pref name=value` overrides a Servo preference, for example `--pref layout_threads=1`.
- **Debug builds** (`cargo run` without `--release`) are slower but have a test hook:
  `REN_TEST_SCRIPT=<file>` drives the interface from a script (`click`, `rclick`, `move`,
  `text`, `key`, `eval`, `memreport`, `wait`, `quit`; see `src/testing.rs`). Release builds
  don't have it.
- `RUST_LOG=ren=info` shows what Ren is doing, `RUST_LOG=ren_ext_host=trace` every extension
  API call.

</details>

<details>
<summary><b>If the build fails</b></summary>

- **"Unable to find libclang"**: LLVM is missing, or `LIBCLANG_PATH` doesn't point at its
  `bin` folder (step 2).
- **"linker `link.exe` not found"**: the Build Tools are missing the "Desktop development with
  C++" workload. Add it in the Visual Studio Installer (**Modify**).
- **"is `cmake` not installed?"** or **NASM not found**: install them (step 1) and open a new
  terminal.
- **Windows, with a `-gnu` toolchain** (`rustup show` lists `x86_64-pc-windows-gnu`): Ren is
  built with MSVC. `rustup default stable-msvc` switches to it.
- **Out of disk space**: Servo is big. `cargo clean` empties `target`, or point Cargo's
  `target-dir` at a roomier drive in `.cargo/config.toml`.

Still stuck? [Report it](https://github.com/VRonGitHub/Ren-Browser/issues) with the end of the
build's output.

</details>

<a id="features"></a>
## 📋 Features

<details open>
<summary><b>🗂️ Tabs and the sidebar</b></summary>

- Vertical tabs with favicons, a loading spinner and close buttons; dimmed tabs are unloaded
  and load again when you click them
- **Essentials** (a grid of your most-used sites), **pinned tabs** and normal tabs, as in Zen
- Tab menu: reload, duplicate, pin, add to Essentials, move to a workspace, unload, close
  other tabs, close
- The address bar shows the site, a lock for secure pages and how many requests your blockers
  stopped; click it to type
- The command bar (Ctrl + T or **New Tab**): open an address, search, or switch to a tab
- Reopen closed tabs (Ctrl + Shift + T); tabs, workspaces and settings come back after a restart
- Back, forward and reload, window controls and resizing built into the sidebar (no Windows
  title bar)

</details>

<details>
<summary><b>🎨 Workspaces and look</b></summary>

- Workspaces with their own tabs, name, icon and colour; the whole window takes on the
  workspace's colour, fading over when you switch
- Compact mode (Ctrl + Alt + C): only the page shows, and the sidebar floats in when the
  pointer reaches the left edge
- Pages sit in a rounded card with a soft shadow, like Zen's
- Native menus for the page (with extensions' items), drop-down lists, dialogs, sign-in
  prompts and file pickers

</details>

<details>
<summary><b>🪶 Memory</b></summary>

- One process for everything: the interface, every tab and every extension
- Tabs you haven't used for 10 minutes unload by themselves (Settings: 0–120 minutes, 0 is
  never)
- When your PC's memory is more than 85 % full, background tabs unload, the oldest first
  (Settings: 50–99 %)
- Only the tab you were on loads at start; the others wait until you open them
- Extensions' background pages (Manifest V3) start when they're needed and stop when idle;
  their filter lists are compiled only while switched on
- The sidebar shows Ren's memory use live

</details>

<details>
<summary><b>⌨️ Keyboard shortcuts</b></summary>

| Keys | Does |
| --- | --- |
| Ctrl + T | New tab (command bar) |
| Ctrl + Shift + T | Reopen the last closed tab |
| Ctrl + W | Close the tab |
| Ctrl + Tab / Ctrl + Shift + Tab | Next / previous tab |
| Ctrl + 1 … 8, Ctrl + 9 | Go to that tab, the last tab |
| Ctrl + L, Alt + D, F6 | Edit the address |
| Ctrl + R, F5 | Reload |
| Alt + ← / Alt + → | Back / forward |
| Ctrl + = / Ctrl + - / Ctrl + 0 | Zoom in / out / reset |
| F11 | Full screen |
| Ctrl + Alt + C | Compact mode |
| Ctrl + Shift + D | Pin or unpin the tab |
| Ctrl + Shift + E | Extensions |
| Ctrl + , | Settings |
| Esc | Close the extension popup or menu |

</details>

<a id="extensions"></a>
## 🧩 Extensions

Ren runs WebExtensions, the extension format of Chrome, Edge and Firefox, with its own
implementation of their APIs in Rust (`crates/ren-ext-*`). Install one from the puzzle button
at the bottom of the sidebar (**Install from file…** for a `.xpi`, `.crx` or `.zip`, **Load
unpacked…** for a folder), by dropping the file onto the window, or with `--load-extension`.

| API | What works |
| --- | --- |
| `runtime` | Messages and ports between pages, content scripts and the background, `getURL`, `getManifest`, `onInstalled`, `onStartup`, `openOptionsPage`, `reload` |
| `storage` | `local`, `sync` (kept on this PC), `session` and `managed`, with `onChanged` and `getKeys` |
| `tabs`, `windows` | Query, create, update, reload, duplicate and close tabs; messages to tabs; tab events |
| `scripting` | `executeScript`, `insertCSS` / `removeCSS`, and registered content scripts |
| `declarativeNetRequest` | Static, dynamic and session rules: block, allow, allow all requests, upgrade to HTTPS and redirects; matched-rule counts on the action badge |
| `action` / `browserAction` | Toolbar buttons with icons, badges and popups |
| `contextMenus` / `menus` | Items in the page's right-click menu |
| `alarms`, `permissions`, `i18n`, `notifications` | The basics of each |

Content scripts (and their CSS) run on the pages and frames they ask for, from document start,
end or idle. `examples/hello-extension` is a small extension that uses most of it.

**Tested:** uBlock Origin Lite (its Firefox build): network blocking, cosmetic filtering and its
popup.

**Not yet:** blocking `webRequest` (Manifest V2 ad blockers such as the full uBlock Origin need
it), real service workers (Manifest V3 background scripts run in a hidden page instead), icons
made with `imageData`, DevTools pages and the extension stores (install from files for now).

<a id="privacy"></a>
## 🔒 Privacy

- **No telemetry**, no accounts, no update checks: Ren only connects to the sites you open, and
  to your search engine when you search from the address bar (DuckDuckGo unless you pick
  another in Settings).
- **Your data** (tabs, settings, cookies, site storage and extensions) is kept in
  `%APPDATA%\Ren`. Settings → Privacy clears cookies and the cache.
- Ren presents itself to sites as Firefox on Windows, so they send their normal pages.

<a id="architecture"></a>
## 🏗️ Architecture

| Folder | What's in it |
| --- | --- |
| `src` | The browser: window and event loop, tabs and sessions, Servo integration, input, memory management |
| `src/ui` | The interface (egui): sidebar, overlays, command bar, panels, theme and icons |
| `src/extensions` | How the browser hosts extensions: the `ren-extension://` scheme, background pages, popups, request blocking |
| `crates/ren-ext-core` | Manifests, match patterns, i18n, installing `.xpi` / `.crx` / `.zip`, and the declarativeNetRequest engine |
| `crates/ren-ext-bridge` | The `chrome.*` / `browser.*` JavaScript shim and the bridge it talks to Rust through |
| `crates/ren-ext-host` | The extension API host: state, storage, messaging, tabs, scripting, rules and UI items |
| `crates/ren-setup` | The Windows installer and uninstaller |
| `examples/hello-extension` | A small test extension |

<a id="faq"></a>
## ❓ FAQ

<details>
<summary><b>Is this Zen Browser?</b></summary>

No. Zen is built on Firefox, and its engine (Gecko) is C++. Ren is a separate browser written
in Rust that borrows Zen's look: the vertical sidebar, workspaces, Essentials and compact mode.

</details>

<details>
<summary><b>Why Servo?</b></summary>

It is the web engine written in Rust, and it can be embedded as a library. That makes a browser
that is Rust from the page renderer to the buttons possible, and it lets Ren keep everything in
one process.

</details>

<details>
<summary><b>A site looks broken</b></summary>

Most likely Servo doesn't support something the site uses yet (for example some newer CSS
selectors, or parts of video and WebGL). Servo improves quickly, and Ren follows its releases.
Please [report it](https://github.com/VRonGitHub/Ren-Browser/issues) with the address.

</details>

<details>
<summary><b>Can I use my Chrome or Firefox extensions?</b></summary>

Many, if you have their file: download the `.xpi` (Firefox) or `.crx` / `.zip` (Chrome) and
install it from the puzzle button. Extensions that need blocking `webRequest`, DevTools or
native messaging don't work yet (see [Extensions](#extensions)).

</details>

<details>
<summary><b>Does it run on Linux or macOS?</b></summary>

Not yet. Servo and Ren's interface work there, but Ren has only been built and tested on
Windows so far.

</details>

## 🤝 Contributing

Bug reports, ideas and pull requests are welcome: open an
[issue](https://github.com/VRonGitHub/Ren-Browser/issues) to start. Before a pull request,
please run:

```sh
cargo test --workspace
cargo clippy --workspace
```

By contributing you agree that your contribution is released under the project's licence.

## 📜 License

Ren is released under the [Mozilla Public License 2.0](LICENSE), the same licence as Servo.
Parts of `src` (keyboard handling, the event loop's structure) are adapted from servoshell,
Servo's example browser. Zen Browser's name and design belong to its authors; Ren isn't
affiliated with them.

<div align="center">
<sub>Made with 🦀 and Rust, on the <a href="https://servo.org">Servo</a> engine.</sub>
</div>
