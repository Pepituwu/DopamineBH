# Setup, CLI & Updating Guide

## Prerequisites

- A legal Steam installation of Brawlhalla (tested with `11.01.17529` on Windows, Linux, and macOS Steam).
- Python 3.11+, Clang/LLVM (or GCC) C & C++ toolchain, and Rust (`cargo`) to build `DopamineBH Studio`.

---

## Per-OS Installation

### Windows (`x86_64`, MSYS2 CLANG64 — no admin required)

- **One-Click Installer**: Build or run `dist/DopamineBH-Setup-x64.exe` (`python dopamine.py installer`). The self-contained Setup wizard installs **DopamineBH Studio** into `%LOCALAPPDATA%\DopamineBH`, automatically installs Python 3.12 (user scope) and MSYS2 CLANG64 + static HashLink libraries if missing, bootstraps the portable `.tools/` toolchain (`dopamine.py setup`), creates Start Menu & Desktop shortcuts, and registers a per-user uninstaller — with zero administrator privileges required. Supports headless CLI flags (`DopamineBH-Setup-x64.exe --silent --dir <path>`).
- **Manual Setup**:
  1. Install Python 3.11+ (`winget install Python.Python.3.12`) and MSYS2 (`winget install MSYS2.MSYS2`).
  2. Install the CLANG64 LLVM toolchain and static HashLink dependencies in an MSYS2 shell (or `C:\msys64\usr\bin\bash.exe -lc`):
     ```bash
     pacman -S --needed --noconfirm mingw-w64-clang-x86_64-clang mingw-w64-clang-x86_64-lld mingw-w64-clang-x86_64-llvm mingw-w64-clang-x86_64-libpng mingw-w64-clang-x86_64-libjpeg-turbo mingw-w64-clang-x86_64-libuv mingw-w64-clang-x86_64-zlib
     ```
  3. Add `C:\msys64\clang64\bin` to your User `PATH`.
  4. For building `DopamineBH Studio` from source, install Rust (`rustup`) with the matching LLVM target: `rustup default stable-x86_64-pc-windows-gnullvm`.
  5. DirectX 11 (`d3d11`, `dxgi`, `d3dcompiler`) and Windows SDK import libraries are bundled with MSYS2 CLANG64; `DopamineBH.exe` links `libpng`, `libturbojpeg`, `libuv`, `zlib`, and `libc++` statically so it runs standalone alongside `Adobe AIR.dll`.

### Linux (`x86_64`)

- **One-Click Installer**: Build or run `dist/DopamineBH-Setup-linux-x86_64` (`python3 dopamine.py installer`). The self-contained Setup wizard installs **DopamineBH Studio** into `$XDG_DATA_HOME/DopamineBH` (default `~/.local/share/DopamineBH`), detects your distro (`pacman` / `apt-get` / `dnf`, or user-local `brew` on **Bazzite / Fedora Atomic** with zero admin privileges or reboot) and installs missing C/C++/SDL2/HashLink packages (plus optional Wine or MinGW-w64 + Steam Proton for Wwise game audio), bootstraps the portable `.tools/` toolchain (`dopamine.py setup`), installs `~/.local/bin/dopamine-studio`, Application Menu & Desktop `.desktop` entries, and writes `<install_dir>/uninstall-dopaminebh.sh`. Supports headless CLI flags (`./dist/DopamineBH-Setup-linux-x86_64 --silent --dir <path>`).
- **Manual System Packages**:
  - **Arch / CachyOS**: `clang gcc pkgconf python git rust sdl2 libglvnd libpng libjpeg-turbo libuv zlib libxkbcommon openssl fontconfig libxcb ttf-dejavu` (+ optional `wine` for Wwise game audio)
  - **Debian / Ubuntu**: `clang gcc g++ pkg-config python3 git cargo libsdl2-dev libgl-dev libpng-dev libturbojpeg0-dev libuv1-dev zlib1g-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libssl-dev libfontconfig1-dev fonts-dejavu-core` (+ optional `wine wine64-tools` for Wwise game audio)
  - **Fedora**: `clang gcc gcc-c++ pkgconf-pkg-config python3 git cargo SDL2-devel mesa-libGL-devel libpng-devel turbojpeg-devel libuv-devel zlib-devel libxcb-devel libxkbcommon-devel openssl-devel fontconfig-devel dejavu-sans-fonts` (+ optional `wine wine-devel` for Wwise game audio)
  - **Bazzite / Fedora Atomic (Homebrew — no root or reboot required)**: `brew install sdl2-compat libpng jpeg-turbo libuv` (+ optional `brew install mingw-w64` to build the Wwise audio helper using Steam's built-in Proton runtime; links directly against host `/usr/lib64/libGL.so.1` and `/usr/lib64/libSDL2-2.0.so.0`)
  - Note: Native Wayland OpenGL works out of the box; if a compositor has SDL2/Wayland context issues, run with `SDL_VIDEODRIVER=x11`.

### macOS (`arm64` Apple Silicon / `x86_64` Intel — no admin required)

- **One-Click Installer**: Build or open `dist/DopamineBH-Setup-macos-arm64.dmg` (`python3 dopamine.py installer`) and run `Install DopamineBH Studio.app`. The self-contained Setup wizard installs **DopamineBH Studio.app** into `~/Applications/DopamineBH Studio.app` (or `/Applications`), ad-hoc signs the bundle, verifies Xcode CLT / Homebrew / Python 3.11+ / native HashLink libraries (`sdl2-compat`, `libpng`, `jpeg-turbo`, `libuv`, `zlib`) and optional Rosetta 2 (for the out-of-process `x86_64` Wwise audio helper), and bootstraps the portable `.tools/` toolchain (`dopamine.py setup`). Supports headless CLI flags (`DopamineBH-Setup-macos --silent --dir <path>`).
- **Manual Setup (Homebrew)**:
  ```bash
  brew install python@3.12 sdl2-compat libpng jpeg-turbo libuv zlib
  ```
  Plus Xcode Command Line Tools (`xcode-select --install`) and optional Rosetta 2 (`softwareupdate --install-rosetta`) on Apple Silicon for Wwise audio.

---

## CLI Reference (`dopamine.py`)

```bash
# 1. Bootstrap portable Haxe 4.3.7, HashLink 1.15 source, Heaps 2.1.0, JRE 21, and FFDec into .tools/
python3 dopamine.py setup
python3 dopamine.py doctor

# 2. Convert your local BrawlhallaAir.swf and compile the native AOT binary into build/client/DopamineBH
python3 dopamine.py build

# 3. Run an isolated offline smoke/benchmark run (writes telemetry to build/bench/storage/dopamine-telemetry.json)
python3 dopamine.py bench --seconds 35 --fps 120

# 4. Launch the client normally (or pass --offline for isolated saves & blocked network;
#    auto-loads enabled mods from build/mods-active/ via DOPAMINE_MODS_DIR — see docs/MODS.md)
python3 dopamine.py run

# 5. Build and launch the OS-specific DopamineBH Studio GUI
python3 dopamine.py launcher

# 6. Verify/test Steam Online attestation ticket generation
python3 dopamine.py online --ticket

# 7. Package the self-contained OS installer or standalone updater into dist/
#    Linux   -> dist/DopamineBH-Setup-linux-x86_64       / dist/DopamineBH-Updater-linux-x86_64
#    macOS   -> dist/DopamineBH-Setup-macos-<arch>.dmg   / dist/DopamineBH-Updater-macos-<arch>
#    Windows -> dist/DopamineBH-Setup-x64.exe            / dist/DopamineBH-Updater-windows-x64.exe
python3 dopamine.py installer
python3 dopamine.py updater

# 8. Run C, Python, and Rust test suites
python3 dopamine.py test
```

---

## Ranked Loading Stats (1v1, 2v2, Unranked & Private 1v1)

When a Ranked 1v1, Ranked 2v2, unranked 1v1, or private/custom online 1v1 match loads, DopamineBH shows ranked stats without touching the vanilla legend cards (vertical player + legend panels beside the cards in 1v1; compact team bars above each team's pair of cards in 2v2): tier, current and peak Elo, wins, losses, win rate, games, rank, and the Elo won or lost (shown in Ranked matches only). Toggle it in **Options → Preferences → Ranked Loading Stats**.

- Local player/team records come directly from the game's ranked info; opponent records are fetched from the keyless official Brawlhalla v1 API (`/v1/player/stats?mode=ranked_1v1` and `/v1/player/teams`) with an in-memory client cache — no API key or backend required.
- In unranked/private matches, panels only appear for 2-player human online matches (automatically skipped for bots, Training, tutorials, offline/couch, and 3+ player lobbies).
- The Elo at stake follows Brawlhalla's Elo update: K = 32 up to 2400 Elo, 10 above, ×3 during placement matches, rounded, never below 200.

---

## Updating

### Via DopamineBH Studio

Open **Updates** in the sidebar -> **Check for Updates** -> **Update Now**. Studio downloads the platform's `DopamineBH-Updater-*` asset (verifying `SHA256SUMS.txt` when present), checks system/Rust dependencies, pulls the latest release sources while preserving `build/` and `.tools/`, syncs `.tools/`, and rebuilds the Studio binary (plus the native client if **Also rebuild native client** is checked).

### Via Standalone Updater CLI

When running `DopamineBH-Updater-*` directly from a terminal:

```text
--root <path>         DopamineBH workspace/install directory (auto-detected if inside repo/default install dir)
--launcher-bin <path> Active DopamineBH Studio binary to replace after rebuilding
--tag <tag>           Target GitHub release tag (defaults to latest release)
--repo <owner/repo>   GitHub repository (default: Dopamine-Apostols/Dopamine)
--skip-deps           Skip checking/installing system, Rust, and .tools/ dependencies
--skip-pull           Skip pulling git/release source modifications
--skip-build          Skip rebuilding DopamineBH Studio launcher
--rebuild-client      Also rebuild native Brawlhalla client (`dopamine.py build`)
--game <path>         Steam Brawlhalla path (used with --rebuild-client)
--allow-dirty         Allow updating when git tree has uncommitted local changes (skips git pull)
--restart             Relaunch DopamineBH Studio after a successful update
--check-deps          Inspect required dependencies and print JSON summary
```
