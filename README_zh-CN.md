<div align="center">
    <img src="assets/icons/launcher.svg" width="128" height="128" alt="Craft Port" />
    <h1>Craft Port</h1>
    <p>基于 GTK 4、libadwaita 和 Relm4 构建的原生 GNOME 风格 Minecraft 启动器。</p>
    <p><a href="README.md">English</a> | 简体中文</p>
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

## 界面预览

<table>
    <tr>
        <td><img src="docs/screenshots/home-light.png" alt="主页（浅色）" /></td>
        <td><img src="docs/screenshots/home-dark.png" alt="主页（深色）" /></td>
    </tr>
    <tr>
        <td align="center">主页（浅色）</td>
        <td align="center">主页（深色）</td>
    </tr>
    <tr>
        <td><img src="docs/screenshots/download.png" alt="下载中心" /></td>
        <td><img src="docs/screenshots/instances.png" alt="实例管理" /></td>
    </tr>
    <tr>
        <td align="center">下载中心（Modrinth &amp; CurseForge）</td>
        <td align="center">多实例管理</td>
    </tr>
</table>

## 特性

- 在任务视图中异步下载，不弹阻塞式进度对话框
- 单窗口设计（应用内对话框与导航视图），适配 Wayland 和平铺窗口管理器
- 支持 ARM64（`aarch64`）与 musl 发行版
- 通过系统密钥环保存微软 OAuth 凭据，不以明文落盘
- 支持 Vanilla、Fabric、Quilt、Forge、NeoForge，以及 Modrinth 和 CurseForge 整合包
- 内置 Modrinth 和 CurseForge 下载中心（支持模组更新与 BMCLAPI 镜像）
- 内置 Java 管理，支持检测本地运行时及下载 Adoptium / Azul Zulu
- 独立隔离的实例目录，支持单独配置 JVM、环境变量、独立显卡和日志

## 安装方式

> **注意**  
> 原生包需要 GTK >= 4.22 和 libadwaita >= 1.9。较旧的 LTS 发行版请使用 **AppImage** 或 **Flatpak**。

### AppImage

通过 AM 安装（推荐）：

```bash
am -i craft-port
```

或从 [GitHub Releases](https://github.com/craftportapp/craft-port/releases) 手动下载运行：

```bash
chmod +x craft-port-*.AppImage
./craft-port-*.AppImage
```

### Flatpak

适用于绝大多数已安装 Flatpak 的 Linux 发行版：

```bash
flatpak install --user craft-port-*.flatpak
flatpak run io.github.craftportapp.CraftPort
```

### Arch Linux

```bash
sudo pacman -U craft-port-*.pkg.tar.zst
```

### Fedora（Fedora 44+, Copr / .rpm）

通过 [Fedora Copr](https://copr.fedorainfracloud.org/coprs/zhenyan121/craft-port/) 安装（推荐）：

```bash
sudo dnf copr enable zhenyan121/craft-port
sudo dnf install craft-port
```

或从 GitHub Releases 手动下载 `.rpm` 安装：

```bash
sudo dnf install ./craft-port-*.rpm
```

### Debian / Ubuntu（Ubuntu 26.04+ / Debian Testing+）

```bash
sudo apt install ./craft-port_*.deb
```

### ARM64 / musl

暂未提供预编译包，请[从源码构建](#从源码构建)。

### macOS（实验性支持）

暂未提供预编译包，请[从源码构建](#从源码构建)。测试环境与已知的 GTK4 上游问题请参阅 [macOS 支持现状与已知问题](docs/macos_zh-CN.md)。

## 从源码构建

### 1. 安装系统依赖

- **Rust**：最新稳定版工具链（支持 `edition = "2024"`）
- **GTK 4**（`>= 4.22`）与 **libadwaita**（`>= 1.9`）开发库
- **GLib / libxml2 工具**：`glib-compile-resources` 与 `xmllint`（用于编译内嵌图标资源）
- **OpenSSL**：开发库（用于 HTTPS/TLS）

**Arch Linux：**

```bash
sudo pacman -S --needed base-devel pkgconf gtk4 libadwaita glib2-devel openssl libxml2
```

**Fedora (44+)：**

```bash
sudo dnf install -y gcc pkg-config gtk4-devel libadwaita-devel glib2-devel openssl-devel libxml2
```

**Ubuntu (26.04+)：**

```bash
sudo apt-get update
sudo apt-get install -y build-essential pkg-config libgtk-4-dev libadwaita-1-dev libssl-dev libxml2-utils
```

**macOS（Homebrew）：**

```bash
brew install pkgconf gtk4 libadwaita adwaita-icon-theme
```

### 2. 编译与运行

克隆仓库：

```bash
git clone https://github.com/craftportapp/craft-port.git
cd craft-port
```

运行 Debug 版本：

```bash
cargo run
```

编译 Release 版本：

```bash
cargo build --release
```

### 3. 开发与代码规范

本项目使用 `pre-commit` 在提交前自动运行 `cargo fmt` 和 `cargo clippy` 检查。

安装 pre-commit 钩子：

```bash
pre-commit install
```

手动运行检查：

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
```

## 开源协议

本项目基于 GPL-3.0-or-later 协议开源，详情请参阅 LICENSE。

> 本项目并非官方 Minecraft 产品，未获得 Mojang 或 Microsoft 的批准，亦与其无任何关联。
