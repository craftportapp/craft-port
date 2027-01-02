# macOS 支持现状与已知问题

目前 macOS 为实验性支持。游戏安装、下载、Java 管理以及现代版本（LWJGL 3）的启动流程均已验证通过，但 GTK4 macOS 后端目前存在部分上游问题。

## 测试环境

*为了最大程度贴近~~真实~~用户的极端硬件组合，本轮验证在以下「标准」环境中完成：*

### x86_64

- **系统**：macOS Tahoe 26.7.5（`x86_64`）
- **硬件（系统报告）**：
  - 机型：iMac
  - CPU：2.5 GHz 八核 Intel Core i9
  - 内存：15 GB 2666 MHz DDR4
  - 显卡：`AMD - GeForce RTX 5060 Laptop GPU 8 GB`（OpenGL `2.1 Metal - 90.5`）
  - 说明：该环境为 Arch Linux 宿主机通过 Reims vGPU 虚拟化运行，涉及底层显卡驱动或旧版 OpenGL 2.1 的图形表现需以真机为准。
- **依赖环境**：MacPorts（`+quartz`）
- **Java 运行时**：MacPorts Eclipse Temurin JDK 25、Craft Port 托管下载的 Temurin JDK 8（`1.8.0_514`）

![macOS x86_64 测试环境与运行效果](screenshots/macos-preview-x86_64.webp)

### arm64

- **系统**：macOS Golden Gate 27.2.1（`arm64`）
- **硬件（系统报告）**：
  - 机型：5 英寸「MacBook Air (M1)」（`V2463A`）
  - CPU：`Apple M1 (2+6)`
  - 内存：`14.76 GB`
  - 显卡：`QUALCOMM Adreno (TM) 830`（`Vulkan 1.2.350` / `MoltenVK 1.4.2`）
  - 说明：该环境为 iQOO Neo10 Pro+ 通过 iDroid 运行，仅验证 Vulkan 版本（Minecraft 26.4），涉及底层显卡驱动及 OpenGL 的图形表现需以真机为准。
- **依赖环境**：Homebrew（`GSK_RENDERER=cairo`）
- **Java 运行时**：JDK 25（`25.0.5.1`）

![macOS arm64 测试环境与运行效果](screenshots/macos-preview-arm64.webp)

## 已知问题清单

以下均为 GTK4 macOS 后端的上游问题，与启动器自身逻辑无关。

### 窗口压到 Dock / 菜单栏 / 屏幕边缘弹出浮层时崩溃

相关上游 Issue：[GNOME GTK #8616](https://gitlab.gnome.org/GNOME/gtk/-/issues/8616)

- **现象**：弹出 popover、下拉框、菜单或悬停触发 tooltip 时，如果控件锚点落在屏幕 `workarea` 之外（例如窗口底边压住 Dock、靠近顶部菜单栏或拖出屏幕边缘），进程会直接崩溃退出。

- **日志**：
  ```text
  Gdk-CRITICAL **: gdk_macos_monitor_get_workarea: assertion 'GDK_IS_MACOS_MONITOR (self)' failed
  thread 'main' panicked at .../library/panic_abort/src/lib.rs:28:5:
  internal error: entered unreachable code
  ```
- **原因**：GTK4 macOS 后端的 `gdk_macos_popup_surface_layout()` 在锚点超出 `workarea` 时没有回退到主显示器，直接将 `NULL` 传入 `gdk_macos_monitor_get_workarea()`，导致未初始化的坐标被交给 AppKit 并抛出 `NSException`。
- **规避方式**：避免在窗口压住 Dock 或屏幕边缘的位置触发弹窗与 tooltip。

### 从访达拖拽 `.mrpack` 文件到窗口无反应

- **现象**：从访达（Finder）将 `.mrpack` 拖入窗口时，光标会正常显示绿色 `+` 号，但松手后没有任何反应（不会进入安装页，也不会弹出错误提示）。
- **原因**：开启 `GDK_DEBUG=dnd` 可见 GTK4 已将访达的 `public.file-url` 映射为 `text/uri-list` 并通过拖拽校验，但松手后 GTK4 macOS 后端未将反序列化结果交给 `GtkDropTarget` 的 `drop` 回调。
- **规避方式**：使用界面内的「导入本地整合包」通过系统文件选择器导入。
