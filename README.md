<div align="center">
        <img src="assets/icons/launcher.svg" width="128" height="128" alt="Craft Port" />
        <h1>Craft Port</h1>
        <p>A native GNOME Minecraft launcher built with GTK 4, libadwaita, and Relm4.</p>
        <p>English | <a href="README_zh-CN.md">简体中文</a></p>
        <p>
            <a href="https://github.com/craftportapp/craft-port/releases">
                <img src="https://img.shields.io/github/v/release/craftportapp/craft-port?include_prereleases&style=flat-square" alt="Release" />
            </a>
            <a href="https://github.com/craftportapp/craft-port/actions/workflows/ci.yaml">
                <img src="https://img.shields.io/github/actions/workflow/status/craftportapp/craft-port/ci.yaml?branch=main&style=flat-square&label=CI" alt="CI" />
            </a>
            <a href="LICENSE">
                <img src="https://img.shields.io/github/license/craftportapp/craft-port?style=flat-square" alt="License" />
            </a>
        </p>
</div>

> **Disclaimer**  
> NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.

## Screenshots

<table>
    <tr>
        <td><img src="docs/screenshots/home-light.png" alt="Home (Light)" /></td>
        <td><img src="docs/screenshots/home-dark.png" alt="Home (Dark)" /></td>
    </tr>
    <tr>
        <td align="center">Home (Light)</td>
        <td align="center">Home (Dark)</td>
    </tr>
    <tr>
        <td><img src="docs/screenshots/download.png" alt="Download Center" /></td>
        <td><img src="docs/screenshots/instances.png" alt="Instances" /></td>
    </tr>
    <tr>
        <td align="center">Download Center (Modrinth &amp; CurseForge)</td>
        <td align="center">Instances</td>
    </tr>
</table>

## Features

- Native GTK 4 and libadwaita UI with automatic light/dark themes and English / Simplified Chinese localization
- Non-blocking downloads in the Tasks view (game versions, loaders, mods, modpacks, Java) with no blocking progress dialogs
- Single-window design using in-window dialogs and navigation views, without spawning external top-level popups
- Wayland and tiling WM friendly (Hyprland, Sway, Niri) with native Wayland support and no stray floating windows
- Supports ARM64 (`aarch64`) and musl distributions
  - ARM64: bundles LWJGL 2/3 native patches to replace or strip x86_64-only natives and downloads ARM64 Java runtimes
  - musl (outside Flatpak): enables system native libraries and the system memory allocator by default, injects `gcompat` via `LD_PRELOAD` when installed
- No plaintext credentials on disk
  - Stores Microsoft OAuth tokens exclusively in the system keyring (Secret Service) with automatic refresh
  - Returns an error if the keyring is unavailable instead of falling back to plaintext
- Supports Vanilla, Fabric, Quilt, Forge, NeoForge, as well as Modrinth and CurseForge modpacks 
- Integrated download center for Modrinth and CurseForge
  - Browse and install mods, modpacks, resource packs, and shaders
  - Manual download fallback and BMCLAPI mirror support
- Built-in Java management: detects local installs and downloads Adoptium or Azul Zulu runtimes
- Isolated per-instance directories with configurable memory limits, JVM arguments, environment variables, discrete GPU selection, and daily log files

## Installation

Download the latest packages from the [GitHub Releases](https://github.com/craftportapp/craft-port/releases) page.

> **Note**  
> Craft Port uses newer GTK 4 (`>= 4.22`) and libadwaita (`>= 1.9`) APIs. If you are on an older LTS Linux distribution, please use **Flatpak** or **AppImage**.

### Flatpak

Works on virtually any Linux distribution with Flatpak installed:

```bash
flatpak install --user craft-port-*.flatpak
flatpak run io.github.craftportapp.CraftPort
```

### AppImage (Portable)

No installation required and compatible across distributions:

```bash
chmod +x craft-port-*.AppImage
./craft-port-*.AppImage
```

### Arch Linux (`.pkg.tar.zst`)

```bash
sudo pacman -U craft-port-*.pkg.tar.zst
```

### Debian / Ubuntu (`.deb`)

Requires Ubuntu 26.04+ or Debian Testing/Sid (GTK `>= 4.22`, libadwaita `>= 1.9`):

```bash
sudo apt install ./craft-port_*.deb
```

### Fedora (Copr / `.rpm`)

Requires Fedora 44+ (GTK `>= 4.22`, libadwaita `>= 1.9`).

Install via [Fedora Copr](https://copr.fedorainfracloud.org/coprs/zhenyan121/craft-port/) (recommended):

```bash
sudo dnf copr enable zhenyan121/craft-port
sudo dnf install craft-port
```

Or install the `.rpm` package manually from GitHub Releases:

```bash
sudo dnf install ./craft-port-*.rpm
```

## Building from Source

### 1. Install System Dependencies

Before building this project, make sure your environment meets the following requirements:

- **Rust**: latest stable toolchain (supporting `edition = "2024"`)
- **GTK 4** (`>= 4.22`) and **libadwaita** (`>= 1.9`) development libraries
- **GLib / libxml2 tools**: `glib-compile-resources` and `xmllint` (for compiling embedded icon resources)
- **OpenSSL**: development libraries (for HTTPS/TLS)

> **Note**  
> Because Craft Port uses newer GTK 4.22 and libadwaita 1.9 APIs, older LTS distributions may not ship sufficiently recent versions in their default repositories.

**Arch Linux:**

```bash
sudo pacman -S --needed base-devel pkgconf gtk4 libadwaita glib2-devel openssl libxml2
```

**Fedora (44+):**

```bash
sudo dnf install -y gcc pkg-config gtk4-devel libadwaita-devel glib2-devel openssl-devel libxml2
```

**Ubuntu (26.04+):**

```bash
sudo apt-get update
sudo apt-get install -y build-essential pkg-config libgtk-4-dev libadwaita-1-dev libssl-dev libxml2-utils
```

### 2. Build and Run

Clone the repository:

```bash
git clone https://github.com/craftportapp/craft-port.git
cd craft-port
```

Run in debug mode:

```bash
cargo run
```

Build the release version:

```bash
cargo build --release
```

### 3. Development and Code Quality

This project uses `pre-commit` to automatically run `cargo fmt` and `cargo clippy` checks before each commit.

Install the pre-commit hooks:

```bash
pre-commit install
```

Run the checks manually:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
```

## License

This project is open source under the GPL-3.0-or-later license. See `/LICENSE` for details.
