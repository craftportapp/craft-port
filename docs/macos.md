# macOS Support Status and Known Issues

macOS support is currently experimental. Game installation, downloads, Java management, and the launch workflow for modern versions (LWJGL 3) have all been verified, though the GTK4 macOS backend currently has some upstream issues.

## Test Environments

*To most closely approximate the extreme hardware combinations of ~~real~~ users, this round of verification was conducted in the following "standard" environments:*

### x86_64

- **OS**: macOS Tahoe 26.7.5 (`x86_64`)
- **Hardware (System Report)**:
  - Model: iMac
  - CPU: 2.5 GHz 8-Core Intel Core i9
  - Memory: 15 GB 2666 MHz DDR4
  - Graphics: `AMD - GeForce RTX 5060 Laptop GPU 8 GB` (OpenGL `2.1 Metal - 90.5`)
  - Note: This environment runs via Reims vGPU virtualization on an Arch Linux host. Graphics behavior involving low-level GPU drivers or legacy OpenGL 2.1 should be verified on real hardware.
- **Dependencies**: MacPorts (`+quartz`)
- **Java Runtime**: MacPorts Eclipse Temurin JDK 25, Craft Port-managed Temurin JDK 8 (`1.8.0_514`)

![macOS x86_64 test environment and runtime preview](screenshots/macos-preview-x86_64.webp)

### arm64

- **OS**: macOS Golden Gate 27.2.1 (`arm64`)
- **Hardware (System Report)**:
  - Model: 5-inch "MacBook Air (M1)" (`V2463A`)
  - CPU: `Apple M1 (2+6)`
  - Memory: `14.76 GB`
  - Graphics: `QUALCOMM Adreno (TM) 830` (`Vulkan 1.2.350` / `MoltenVK 1.4.2`)
  - Note: This environment runs on an iQOO Neo10 Pro+ via iDroid and was only verified with the Vulkan version (Minecraft 26.4). Graphics behavior involving low-level GPU drivers and OpenGL should be verified on real hardware.
- **Dependencies**: Homebrew (`GSK_RENDERER=cairo`)
- **Java Runtime**: JDK 25 (`25.0.5.1`)

![macOS arm64 test environment and runtime preview](screenshots/macos-preview-arm64.webp)

## Known Issues

All of the following are upstream issues in the GTK4 macOS backend and are unrelated to the launcher's own logic.

### Crash when opening popups while the window overlaps the Dock / menu bar / screen edges

Related upstream issue: [GNOME GTK #8616](https://gitlab.gnome.org/GNOME/gtk/-/issues/8616)

- **Symptom**: When opening a popover, dropdown, menu, or triggering a tooltip on hover, if the widget's anchor point falls outside the screen's `workarea` (for example, when the bottom edge of the window overlaps the Dock, sits near the top menu bar, or is dragged past the screen edge), the process crashes and exits immediately.

- **Log**:
  ```text
  Gdk-CRITICAL **: gdk_macos_monitor_get_workarea: assertion 'GDK_IS_MACOS_MONITOR (self)' failed
  thread 'main' panicked at .../library/panic_abort/src/lib.rs:28:5:
  internal error: entered unreachable code
  ```
- **Cause**: When the anchor point is outside the `workarea`, `gdk_macos_popup_surface_layout()` in the GTK4 macOS backend does not fall back to the primary monitor and passes `NULL` directly to `gdk_macos_monitor_get_workarea()`, causing uninitialized coordinates to be handed to AppKit and throwing an `NSException`.
- **Workaround**: Avoid triggering popups and tooltips when the window is overlapping the Dock or screen edges.

### Dragging and dropping `.mrpack` files from Finder onto the window does nothing

- **Symptom**: When dragging a `.mrpack` file from Finder into the window, the cursor properly displays the green `+` icon, but releasing the mouse button does nothing (it neither opens the installation page nor shows an error message).
- **Cause**: With `GDK_DEBUG=dnd` enabled, it can be seen that GTK4 maps Finder's `public.file-url` to `text/uri-list` and passes drag validation, but upon release, the GTK4 macOS backend fails to pass the deserialized result to the `GtkDropTarget` `drop` callback.
- **Workaround**: Use the in-app "Import Local Modpack" option to import via the system file picker.
