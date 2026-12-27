<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/banner-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/banner-light.svg">
  <img alt="Trimline: see every change before it happens" src="assets/banner-light.svg" width="100%">
</picture>

**A previewed, reversible cleaner and optimizer for Windows 10 and 11, written in Rust.**

[![CI](https://github.com/nissay87/trimline-cleaner/actions/workflows/ci.yml/badge.svg)](https://github.com/nissay87/trimline-cleaner/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/nissay87/trimline-cleaner?include_prereleases&color=C41E68)](https://github.com/nissay87/trimline-cleaner/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-0B7D6F)](LICENSE)
![Rust 1.88+](https://img.shields.io/badge/rust-1.88%2B-informational)
![Platforms](https://img.shields.io/badge/platform-Windows%20%7C%20Linux-lightgrey)

[Website](https://nissay87.github.io/trimline-cleaner/) · [Download](https://github.com/nissay87/trimline-cleaner/releases/latest) · [Run from source](#run-from-source) · [Common errors](#common-errors) · [Source code tour](#source-code-tour)

</div>

---

## Contents

- [What it is](#what-it-is)
- [Safety rules](#safety-rules)
- [Features](#features)
- [Download](#download)
- [Run from source](#run-from-source)
- [Common errors](#common-errors)
- [CLI reference](#cli-reference)
- [Source code tour](#source-code-tour)
- [Where Trimline keeps its files](#where-trimline-keeps-its-files)
- [Testing](#testing)
- [How to extend it](#how-to-extend-it)
- [Status and limits](#status-and-limits)
- [Credits](#credits)
- [License](#license)

## What it is

Trimline lists exactly what it will change, waits for your yes, and keeps the old values so you can undo. It has a window (egui) and a command line, both on the same engine.

<div align="center">
<img src="docs/assets/dashboard.png" alt="The Trimline dashboard" width="85%">
<br><sub>The dashboard, captured on Linux in dry-run mode.</sub>
</div>

> [!NOTE]
> Trimline is an original program. It takes ideas from tools such as BleachBit, PatchCleaner, Mem Reduct and QuickCPU, but contains none of their code, names or artwork. See [Credits](#credits).

## Safety rules

These are enforced in code and tests, not only promised here.

| Rule | How it is enforced |
| --- | --- |
| Preview first | The CLI changes nothing without `--yes`. The GUI opens a review window for every action. |
| Registry undo | The old value is journaled before the new one is written. A failed multi-value tweak rolls back what it already wrote. |
| Security stays on | Defender, SmartScreen, UAC and Windows Update are never touched. A test in `catalog.rs` fails if a tweak mentions them. |
| Move before delete | Installer files go to a backup folder with a manifest. Debloat defaults to the current user so apps can be re-registered. |
| Cleaners stay in their lane | Caches, temp, logs and crash dumps only. Never cookies, history, passwords or local storage. |
| No shell surprises | Package names, GUIDs and setting names are validated before reaching PowerShell or `powercfg`. |
| Everything is logged | Cleaners write every deleted or refused path to `audit.log`. |

## Features

### Tweaks: 25 registry tweaks

<details>
<summary>Show all 25</summary>

- **Privacy (9):** advertising ID, activity history, ads and suggestions, web results in Start search, location, clipboard history, feedback prompts, error reporting, diagnostic data.
- **Interface (8):** file extensions, hidden files, taskbar on the left, Explorer opens at This PC, Widgets, Copilot, instant menus, Sticky Keys popup.
- **Performance (4):** background apps, startup delay, Fast Startup, Edge in the background.
- **Gaming (4):** Game DVR, mouse acceleration, network throttling, game scheduling priority.

Run `trimline list` for the exact ids and states. Each tweak says whether it needs Administrator rights.

</details>

### Debloat: 25 apps, remove and restore

<details>
<summary>Show the apps</summary>

| Group | Apps |
| --- | --- |
| Content | News, Weather, Maps |
| Support | Get Help, Tips, Feedback Hub, Quick Assist |
| Productivity | Microsoft 365 hub, Sticky Notes, To Do, Power Automate |
| Communication | People, Skype, Phone Link, Outlook (new), Mail and Calendar |
| Media | Media Player, Movies and TV, Clipchamp, 3D Viewer, Mixed Reality Portal |
| Games and AI | Solitaire Collection, Copilot app |
| Gaming (caution) | Xbox Game Bar, Xbox app |

</details>

- Default scope is **the current user**. Windows keeps the files, so `--restore` can register the app again.
- `--all-users` also deregisters for new accounts and deletes files. **It cannot be restored** except by reinstalling from the Store.
- `--installed` lists every app as Safe, Caution, Unknown or Protected. Protected packages (Store, Edge, shell, runtimes) are refused.

### Power and CPU

Switch plans, add Ultimate Performance, and tune core parking (min/max cores), processor state (min/max percent) and boost mode (0 to 6) through `powercfg`. Presets: `performance`, `efficiency`. Original values are saved to `cpu_backup.json` before the first change; `cpu --reset` restores those. It never runs `powercfg /restoredefaultschemes`. No undervolting.

### Memory

Trims every process's working set and shows RAM before and after. Pages come back on demand, so the gain is often temporary. It does not clear the standby list. `--if-free-below N` trims only when free memory is under N percent.

### Cleaner: 21 rules

<details>
<summary>Show the rule ids</summary>

| Group | Ids |
| --- | --- |
| Windows | `win.user-temp`, `win.system-temp` (admin), `win.inet-cache`, `win.thumbnails`, `win.error-reports`, `win.crash-dumps`, `win.delivery-optimization` (admin) |
| Browsers | `browser.chrome`, `browser.edge`, `browser.brave`, `browser.firefox` |
| GPU shader caches (opt-in) | `gpu.nvidia`, `gpu.d3d`, `gpu.amd` |
| Developer caches (opt-in) | `dev.npm`, `dev.pip`, `dev.yarn`, `dev.nuget` |
| App caches | `app.vscode`, `app.discord`, `app.slack` |

</details>

Files newer than 24 hours are skipped (`--min-age-hours`). Symlinks are never followed. `--exclude` protects folders.

### Developer cleaner: 10 kinds

`node_modules`, JS `dist`, JS `build`, `.next`, Rust `target`, `__pycache__`, `.gradle`, .NET `bin`, .NET `obj`, Unity `Library`. A folder only counts when the project's marker file sits beside it (for example `package.json` for `node_modules`), so unrelated folders named `build` are never touched. `.git` is never entered.

### AppData cleaner

Finds folders named `cache`, `code cache`, `gpucache`, `dawncache`, `graphitedawncache`, `shadercache`, `grshadercache`, `temp`, `tmp`, `crash reports`, `crashes` under Roaming, Local and LocalLow. It skips `packages`, `windows` and `trimline`, and never offers a whole app folder. Deletion is permanent, so close the app first.

### Duplicate finder

Size, then SHA-256 of the first 64 KiB, then SHA-256 of the whole file. The first copy in each group is always kept, and content is re-verified before deleting. Files under 1 MiB are ignored by default.

### Disk analyzer

Read-only. Largest files, usage by extension, usage by top-level folder. CSV export. No symlink or junction following.

### Installer cache

Finds orphaned `.msi` and `.msp` files in `C:\Windows\Installer` and **moves** them to a backup with a manifest. A file is "in use" if any installed product or patch references a file of the same name. It refuses to run if the reference list is empty or incomplete, or if over 85 percent look orphaned (override with `--force`). `--restore` moves everything back and never overwrites. Needs admin.

### Maintenance and schedule

Fixed commands: component cleanup (DISM), hibernate off, hibernate on, empty Recycle Bin. `schedule create` registers a Windows Task Scheduler task named **Trimline Cleanup** that runs `clean --yes` with default rules. No background process, no startup entry.

## Download

Prebuilt files are attached to each [release](https://github.com/nissay87/trimline-cleaner/releases/latest), built by GitHub Actions:

| Platform | File |
| --- | --- |
| Windows 10/11, 64-bit | `trimline-windows-x86_64.zip` |
| Linux, 64-bit | `trimline-linux-x86_64.tar.gz` |

Each has a `.sha256` file. Verify on Windows with `Get-FileHash .\trimline-windows-x86_64.zip` and on Linux with `sha256sum -c trimline-linux-x86_64.tar.gz.sha256`. There is no macOS build.

> [!WARNING]
> The binaries are not code-signed. Windows SmartScreen may show "Windows protected your PC". Choose **More info**, then **Run anyway**, or build from source.

## Run from source

### What you need

| | Windows 10/11 | Linux (Debian/Ubuntu) |
| --- | --- | --- |
| Rust 1.88 or newer | [rustup.rs](https://rustup.rs) | `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \| sh` |
| C toolchain | Visual Studio Build Tools, workload **Desktop development with C++** (rustup offers to install it) | `sudo apt install build-essential` |
| Git (optional) | [git-scm.com](https://git-scm.com/download/win) | `sudo apt install git` |
| Runtime libraries for the window | none | `sudo apt install libxkbcommon-x11-0 libgl1 libegl1 libwayland-client0` |

You do not need any `-dev` packages. The first build downloads crates and takes about 5 to 10 minutes.

### Steps

```bash
git clone https://github.com/nissay87/trimline-cleaner.git
cd trimline-cleaner

cargo run --release -- gui                       # the window
cargo run --release --no-default-features -- --help   # command line only, builds faster
cargo build --release                            # standalone file in target/release/
cargo test                                       # run the 100 tests
```

On Windows the file is `target\release\trimline.exe`. Open an **Administrator** terminal for anything marked admin. On Linux the Windows-only tools print a message and change nothing; the cleaner, duplicates, analyzer and developer cleaner work.

## Common errors

<details>
<summary><code>'cargo' is not recognized</code></summary>

Your terminal started before Rust was installed. Open a new terminal. Otherwise add `%USERPROFILE%\.cargo\bin` to PATH or rerun rustup.
</details>

<details>
<summary><code>linker `link.exe` not found</code></summary>

Install Build Tools for Visual Studio and tick **Desktop development with C++**, then open a new terminal.
</details>

<details>
<summary><code>requires rustc 1.88</code> or <code>feature `edition2024` is required</code></summary>

Run `rustup update stable` and check `rustc --version`.
</details>

<details>
<summary><code>linker `cc` not found</code> (Linux)</summary>

`sudo apt install build-essential`.
</details>

<details>
<summary>The window does not open on Linux (Wayland, X11, GL or libxkbcommon errors)</summary>

Install `libxkbcommon-x11-0 libgl1 libegl1 libwayland-client0`. A desktop session is required: plain SSH has no display, and WSL needs WSLg (Windows 11). Without a display, build with `--no-default-features` and use the CLI.
</details>

<details>
<summary>Cargo cannot download crates (network or SSL errors)</summary>

Check the connection and set `HTTPS_PROXY` if you use a proxy. If crates.io is blocked or slow, add a mirror under `[source]` in `~/.cargo/config.toml` (`%USERPROFILE%\.cargo\config.toml` on Windows).
</details>

<details>
<summary><code>Access is denied</code> or cannot read <code>C:\Windows\Installer</code></summary>

The item writes to machine-wide locations. Rerun from an Administrator terminal.
</details>

<details>
<summary>On Windows, <code>trimline.exe</code> opens only a black console and no window</summary>

The window could not start with your graphics driver. Trimline tries OpenGL first and then DirectX/Vulkan, and prints which one it is using. Force one with `trimline.exe gui --renderer glow` or `trimline.exe gui --renderer wgpu` (or set `TRIMLINE_RENDERER`). Update your graphics driver, and note that virtual machines without 3D acceleration often cannot open it. The command line still works. If nothing helps, open an issue with the console text.
</details>

<details>
<summary><code>... is only available on Windows</code></summary>

You are on Linux. Registry, `powercfg`, PowerShell and Task Scheduler do not exist there, so those tools stop cleanly.
</details>

<details>
<summary>SmartScreen warns, or antivirus removes <code>trimline.exe</code></summary>

The binary is unsigned. Use **More info, Run anyway**, or build from source. Antivirus tools are sometimes cautious about registry editors; compare the `.sha256` or whitelist your build folder.
</details>

<details>
<summary>An app will not uninstall</summary>

Windows refuses some packages, or the app is open. Close it and retry as administrator. Protected packages are blocked on purpose.
</details>

<details>
<summary>Power plan list is empty on a non-English Windows</summary>

Listing plans reads English `powercfg` labels. CPU settings do not depend on language, and you can activate a plan by id: `trimline power <GUID>`.
</details>

<details>
<summary>Build is very slow or runs out of memory</summary>

The release profile uses LTO. Try `cargo build --release --no-default-features` or a plain `cargo build`, and close other programs.
</details>

<details>
<summary>Odd build errors inside OneDrive or a very long path</summary>

Move the project to a short local path such as `C:\dev\trimline-cleaner`.
</details>

## CLI reference

Every command is a preview unless you pass `--yes`. Add `--json` for machine-readable output.

| Command | Purpose |
| --- | --- |
| `gui [--renderer glow\|wgpu]` | Open the window (default with no command) |
| `list` | List the 25 tweaks and their state |
| `preview <ids>` / `apply <ids> --yes` / `revert <ids>` | Show, apply, undo tweaks |
| `debloat [pkg] [--restore] [--installed] [--all-users] [--yes]` | List, remove, restore apps |
| `power [GUID]` | List power plans or activate one |
| `cpu [--preset performance\|efficiency] [--min-cores N --max-cores N --min-state N --max-state N --boost N] [--ac-only] [--reset] [--yes]` | Show or tune the CPU |
| `memory [--trim] [--if-free-below PCT]` | Show or trim RAM |
| `clean [ids] [--list] [--all] [--category C] [--exclude P] [--min-age-hours H] [--yes]` | Cleaner rules |
| `dev <path> [--depth N] [--min-age-days D] [--kind K] [--yes]` | Developer build folders |
| `appdata [--depth N] [--min-age-days D] [--yes]` | AppData junk folders |
| `dupes <path> [--min-kib N] [--exclude P] [--yes]` | Duplicate files |
| `analyze <path> [--top N] [--csv FILE]` | Disk usage report |
| `installer [--move] [--restore] [--to DIR] [--exclude P] [--force] [--yes]` | Orphaned installer files |
| `tools [id] [--yes]` | Maintenance commands |
| `schedule create --time HH:MM --every daily\|weekly` / `schedule remove` | Scheduled cleanup |

Run `trimline <command> --help` for the authoritative flag list.

## Source code tour

About 7,000 lines of Rust under `src/`.

```mermaid
flowchart LR
    CLI[main.rs<br/>clap CLI] --> ENG
    GUI[gui/<br/>egui window] --> ENG
    subgraph ENG[Engine library]
      T[tweak + catalog] --> E[engine] --> J[journal]
      E --> R[registry backend]
      D[debloat] --> PS[(PowerShell)]
      C[cpu / power] --> PC[(powercfg)]
      CL[rules + cleanup + glob] --> A[audit log]
      X[devclean / appdata / dupes / analyzer / installer]
    end
```

The engine is OS-neutral and has no UI code. Both front ends call the same functions. Windows-only effects sit behind traits or closures so they can be faked in tests.

### Layout

| File | Lines | Purpose |
| --- | ---: | --- |
| `src/lib.rs` | 37 | Module list |
| `src/error.rs` | 33 | Tiny `Error(String)` type |
| `src/tweak.rs` | 95 | Data model: `Hive`, `RegValue`, `Category`, `RegEdit`, `Tweak`, `TweakState` |
| `src/catalog.rs` | 321 | The 25 tweaks, plus a test banning security keywords |
| `src/registry.rs` | 156 | `RegistryBackend` trait, in-memory dry-run backend, `winreg` backend on Windows |
| `src/journal.rs` | 75 | Undo log keyed by tweak id |
| `src/engine.rs` | 268 | `state`, `plan_apply`, `apply` (all-or-nothing), `revert` |
| `src/debloat.rs` | 309 | App catalog, `Risk`, `Scope`, protected list, script builders, remove and restore |
| `src/power.rs` | 106 | Power plan list, activation, Ultimate Performance |
| `src/cpu.rs` | 405 | CPU settings, presets, `Runner`, backup and reset |
| `src/memory.rs` | 136 | Working-set trim, free-memory guard |
| `src/rules.rs` | 378 | The 21 cleaning rules and path templates |
| `src/glob.rs` | 147 | Small glob matcher |
| `src/cleanup.rs` | 206 | Scan and delete primitives |
| `src/fsutil.rs` | 35 | Shared file helpers |
| `src/audit.rs` | 96 | Append-only deletion log |
| `src/devclean.rs` | 285 | Ten developer folder kinds with markers |
| `src/appdata.rs` | 208 | AppData junk-folder finder |
| `src/dupes.rs` | 236 | Three-stage duplicate finder |
| `src/analyzer.rs` | 198 | Disk usage report and CSV |
| `src/installer.rs` | 432 | Orphaned installer detection, move and restore |
| `src/systools.rs` | 116 | Four fixed maintenance commands |
| `src/schedule.rs` | 100 | Task Scheduler integration |
| `src/sysmon.rs` | 72 | CPU, memory and disk numbers for the dashboard |
| `src/main.rs` | 816 | `clap` command line |
| `src/gui/mod.rs` | 680 | App shell, sidebar, review dialog |
| `src/gui/pages.rs` | 1010 | The 11 pages |
| `src/gui/task.rs` | 108 | Background job helper |

### Module notes

**Tweaks (`tweak.rs`, `catalog.rs`, `engine.rs`, `journal.rs`, `registry.rs`).** A `Tweak` is a list of `RegEdit`s (hive, key, value name, on-value, off-value). `engine::state` compares live values to the edits and reports applied, partly applied or off. `plan_apply` produces the preview lines. `apply` writes the old value to the journal first, then the new one; if any write fails it restores the values already written. Applying twice never overwrites the saved original. `revert` writes the journaled values back, or deletes values that did not exist. `RegistryBackend` is a trait: Windows uses `winreg`, everything else uses `MemoryRegistry`, which is also what the tests use.

**Debloat (`debloat.rs`).** Each catalog entry has a package name, group and `Risk`. `Scope::CurrentUser` runs `Remove-AppxPackage`, which is restorable by re-registering each package's manifest. `Scope::AllUsers` also removes the provisioned package and deletes files. `is_protected` matches a prefix list and is checked before anything is built; package names are validated against a strict character set before being placed in a script.

**Power and CPU (`power.rs`, `cpu.rs`).** Settings are addressed by `powercfg` aliases (`CPMINCORES`, `CPMAXCORES`, `PROCTHROTTLEMIN`, `PROCTHROTTLEMAX`, `PERFBOOSTMODE`). `parse_query` reads values by hex position, so output language does not matter. All commands go through a `Runner` closure, which tests replace. Values are validated before any process starts, and the originals are saved to `cpu_backup.json` first.

**Memory (`memory.rs`).** A fixed PowerShell snippet calls `EmptyWorkingSet` on each process and returns before and after numbers, which `parse_result` reads. `should_trim` implements the free-memory guard.

**Cleaner (`rules.rs`, `glob.rs`, `cleanup.rs`, `audit.rs`).** A rule is an id, label, category, admin flag, opt-in flag and a list of path templates such as `%LOCALAPPDATA%\Google\Chrome\User Data\*\Cache`. Templates expand environment variables and globs. `cleanup` scans without following symlinks, skips files newer than the minimum age, and re-checks each path immediately before deleting. Each decision is appended to `audit.log`.

**Developer and AppData (`devclean.rs`, `appdata.rs`).** `devclean` walks a tree and reports a folder only when its marker file sits beside it, never entering `.git`. `appdata` matches a fixed set of junk folder names and skips protected roots.

**Duplicates (`dupes.rs`).** Group by size, hash the first 64 KiB, then hash whole files only for survivors. Always keeps the first member of a group and re-verifies content before deleting.

**Installer cache (`installer.rs`).** A PowerShell script lists the local package paths of installed products and patches; `parse_refs` reads them. `scan` compares by file name. `looks_suspicious` flags a list that makes more than 85 percent of files orphaned. `move_orphans` moves files and appends to `installer_moved.jsonl`; `restore` reads that manifest and never overwrites.

**Maintenance and schedule (`systools.rs`, `schedule.rs`).** Four commands with fixed text. The scheduled task runs the Trimline binary itself with `clean --yes`.

**GUI (`gui/`).** `task::Job<T>` runs work on a background thread and is polled each frame, so the window never blocks. Destructive actions are stored as a `Pending` value holding an `Action` (immediate) or `BgAction` (background); the review dialog shows the preview and only a click on Apply runs it.

**CLI (`main.rs`).** `clap` derive. A global `--json` flag, and a panic hook that exits quietly when the output pipe is closed (for example `trimline list | head`).

## Where Trimline keeps its files

`%APPDATA%\Trimline` on Windows, `~/.config/trimline` on Linux. Set `TRIMLINE_HOME` to override.

| File | Purpose |
| --- | --- |
| `journal.json` | Old registry values, for tweak undo |
| `audit.log` | Every file the cleaners deleted or refused |
| `cpu_backup.json` | CPU settings from before the first change |
| `installer_moved.jsonl` | Manifest of moved installer files |
| `installer-backup/` | The moved installer files |

## Testing

```bash
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test
```

There are 100 tests. Registry code runs against `MemoryRegistry`, and `powercfg` and PowerShell calls run against fake `Runner`s. File tools run in temporary folders. CI runs the same checks on Linux and Windows, plus a build on Rust 1.88.

## How to extend it

- **Add a tweak:** append a `Tweak` to the list in `src/catalog.rs` with a unique id. The security-keyword test runs automatically.
- **Add a cleaning rule:** add a `Rule` to `src/rules.rs` with path templates. Point only at cache, temp, log or crash paths.
- **Add a developer kind:** add an entry with its folder name and marker files in `src/devclean.rs`.
- **Add a maintenance tool:** add a fixed-text entry in `src/systools.rs`. Never build the command from user input.
- **Add a debloat app:** add the package to the catalog in `src/debloat.rs` with a `Risk`. Check it against the protected list.

Then run the three commands under [Testing](#testing). See [CONTRIBUTING.md](CONTRIBUTING.md).

## Status and limits

> [!IMPORTANT]
> This is an early release. The author tested on Linux. The Windows-only steps (registry, PowerShell, `powercfg`, Task Scheduler) are covered by tests that use stand-ins, but have not been run on a real Windows PC yet. Try them in a virtual machine or after creating a restore point, and please [open an issue](https://github.com/nissay87/trimline-cleaner/issues/new/choose) with the output if something fails.

Not included: drive compression, standby-list clearing, undervolting, registry cleaning, secure deletion, macOS.

## Credits

Ideas came from BleachBit, PatchCleaner, Mem Reduct, QuickCPU, DevNullifier, appdata-cleaner and optimizerDuck. No code, names or artwork were copied. Trimline is not affiliated with Microsoft or any of those projects.

## License

[MIT](LICENSE) © 2026 nissay87
