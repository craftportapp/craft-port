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

- Non-blocking downloads in the Tasks view without blocking progress dialogs
- Single-window design with in-window dialogs and navigation views, friendly to Wayland and tiling WMs
- Supports ARM64 (`aarch64`) and musl distributions
- Stores Microsoft OAuth tokens in the system keyring, never in plaintext on disk
- Supports Vanilla, Fabric, Quilt, Forge, NeoForge, as well as Modrinth and CurseForge modpacks
- Integrated download center for Modrinth and CurseForge (with mod updates and BMCLAPI mirror support)
- Built-in Java management for local detection and Adoptium / Azul Zulu downloads
- Isolated per-instance directories with per-instance JVM, environment, GPU, and logging settings

## Installation

> **Note**  
> Native packages require GTK >= 4.22 and libadwaita >= 1.9. On older LTS distributions, use **AppImage** or **Flatpak**.

### AppImage

Install via AM (recommended):

```bash
am -i craft-port
```

Or download from [GitHub Releases](https://github.com/craftportapp/craft-port/releases) and run manually:

```bash
chmod +x craft-port-*.AppImage
./craft-port-*.AppImage
```

### Flatpak

Works on virtually any Linux distribution with Flatpak installed:

```bash
flatpak install --user craft-port-*.flatpak
flatpak run io.github.craftportapp.CraftPort
```

### Arch Linux

```bash
sudo pacman -U craft-port-*.pkg.tar.zst
```

### Fedora (Fedora 44+, Copr / .rpm)

Install via [Fedora Copr](https://copr.fedorainfracloud.org/coprs/zhenyan121/craft-port/) (recommended):

```bash
sudo dnf copr enable zhenyan121/craft-port
sudo dnf install craft-port
```

Or install the `.rpm` package manually from GitHub Releases:

```bash
sudo dnf install ./craft-port-*.rpm
```

### Debian / Ubuntu (Ubuntu 26.04+ / Debian Testing+)

```bash
sudo apt install ./craft-port_*.deb
```

### ARM64 / musl

No prebuilt packages yet. Please [build from source](#building-from-source).

### macOS (Experimental)

No prebuilt packages yet. Please [build from source](#building-from-source). See [macOS Support Status and Known Issues](docs/macos.md) for tested environments and upstream GTK4 caveats.

## Building from Source

### 1. Install System Dependencies

- **Rust**: latest stable toolchain (supporting `edition = "2024"`)
- **GTK 4** (`>= 4.22`) and **libadwaita** (`>= 1.9`) development libraries
- **GLib / libxml2 tools**: `glib-compile-resources` and `xmllint` (for compiling embedded icon resources)
- **OpenSSL**: development libraries (for HTTPS/TLS)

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

**macOS (Homebrew):**

```bash
brew install pkgconf gtk4 libadwaita adwaita-icon-theme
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

> NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.
