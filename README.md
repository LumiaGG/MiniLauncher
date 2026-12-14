# MiniLauncher

**English** · [简体中文](README.zh-CN.md)

A lightweight native desktop launcher for Windows 10 and 11 (x64), built with Rust and Win32.

<p align="center">
  <img src="docs/images/feature-launcher.png" alt="The MiniLauncher search bar" width="800" />
</p>

## Design

- **Native rendering.** Direct2D, DirectWrite, and DirectComposition provide the rendering pipeline, with support for Windows 11 shadows, rounded corners, accent colors, Mica, and Acrylic.
- **Native input.** Windows IMM32 handles IME composition and candidate windows.
- **On-demand settings.** The GPUI Kit settings app runs in a separate process that exits when its window closes. The launcher uses native Windows APIs throughout.

## Features

### Local search and interaction

- **Fuzzy and Pinyin matching.** Search apps indexed from the Start menu, desktop, and Windows Apps folder, including Microsoft Store apps. Match app names, Chinese characters, full Pinyin, or Pinyin initials.
- **App search settings.** Manage scanned folders, app aliases, pinned apps, and removed apps.
- **Native drag and drop.** Drag files and apps from results to the desktop, File Explorer, or another app.
- **Calculator.** Enter an expression such as `(1024 + 512) * 8` and press Enter to copy the result.
- **Per-monitor DPI.** The launcher opens on the monitor under the pointer and scales to that monitor.

<p align="center">
  <img src="docs/images/feature-search.png" alt="Application search results" width="800" />
</p>

### Plugins

Plugins run in separate processes and communicate with the host over **JSON-RPC 2.0**. The host handles plugin failures and timeouts.

| Plugin | Shortcut or trigger | What it does |
| --- | --- | --- |
| [Everything Search](plugins/everything-search/README.md) | `e query` or the Everything scope | Search files with a running Everything instance and its native query syntax |
| [Arke Search](plugins/arke-search/README.md) | `arke query` or the Arke scope | Search the system-wide filename index by name or extension with Arke 0.12.0 or later |
| [Piin Notes](plugins/piin/README.md) | `piin`, `note`, or `Ctrl+Alt+N` | Save, pin, search, preview, and drag out text and images. Paste images into the search box |
| [Clipboard History](plugins/clipboard-history/README.md) | Empty query, `clip`, or `Ctrl+Alt+V` | Keep text and lossless image history with thumbnails, full-size previews, and drag and drop |
| [Two-Factor Codes (TOTP)](plugins/two-factor/README.md) | `2fa` | Find and generate codes, then press Enter to copy. Windows DPAPI protects local credentials |
| [Path Opener](plugins/path-opener/README.md) | Enter a path or use `path` | Open local files and folders, including paths with environment variables and `file://` URLs |
| [Link Opener](plugins/link-opener/README.md) | Paste a link or use `link` | Open web, email, call, and allowed application links |
| [Caffeine](plugins/caffeine/README.md) | `caf`, `caffeine`, or `awake` | Keep the display on or prevent system sleep, with a timer and tray controls |
| [Process and Port Manager](plugins/process-killer/README.md) | `port`, `kill`, or `ps` | Inspect port usage, process memory, and executable paths, and terminate processes |

The installer includes Everything Search and Arke Search and leaves them disabled in new configurations. Enable them from the Plugins page. The portable package accepts separate plugin ZIPs. See each plugin's README for usage, configuration, and installation details.

Web search is built into the launcher. Enter `g` or `bing` followed by your query to open results in your default browser. Translation and WorkspaceHub integration are available separately from the third-party `MiniLauncher.plugs` project.

## Settings

Enter `>settings` or use the tray icon's context menu to open Settings.

<p align="center">
  <img src="docs/images/feature-settings.png" alt="MiniLauncher settings window" width="800" />
</p>

- **Themes.** Settings follows the configured light/dark theme, Windows accent color, and backdrop material (solid, Mica, or Acrylic), matching the launcher. Plugin confirmation dialogs follow the theme too.
- **Portable data.** Configuration, usage history, and plugins are stored by default in the `data/` folder next to the executable. Open the active folder from General settings. Restart MiniLauncher after switching portable mode to finish migrating data.
- **Install and upgrade.** A fresh portable installation starts with default settings. Installing over an existing copy preserves its data. Data in `%APPDATA%\MiniLauncher` is migrated when you explicitly switch portable mode.
- **Auto-save and validation.** Valid edits are saved and applied automatically. Invalid fields show errors inline. Filter plugins by name, keyword, or enabled state, and filter pinned and removed apps by name, path, or search term.
- **Plugin management.** Install or update plugins from Settings. In-place updates preserve user data. Plugins that expose credential forms and connection tests can be configured and tested there.
- **Search feedback.** Open the status message to view or copy details, retry, or open settings. Empty results offer retry and scope switching. Hover to see full scope names and result paths. Matching text is highlighted in regular result titles.
- **About.** Find the version, project homepage, issue tracker, and offline third-party license information.

## Shortcuts

| Action | Shortcut | Details |
| --- | --- | --- |
| Show or hide | `Alt + Space` | Opens on the monitor under the pointer. Press again or switch focus to hide |
| Go back or cancel | `Esc` | Clear the query, leave a nested view, or hide the launcher |
| Navigate and run | `↑`, `↓`, or `Tab`, then `Enter` | Select and run a result |
| Open the result menu | `Shift + F10`, `→`, or right-click | Run as administrator, open the containing folder, pin by keyword, or remove from results |
| Switch search scope | Hold `Alt` and press an arrow key | Switch between combined, web, and enabled plugin scopes. Defaults are `Alt+1` for combined search and `Alt+3` for web search. Configure `Alt+0–9` in the scope menu settings |
| Preview an image | `Space` on an image result | Open the original clipboard image. Press `Space` or `Esc` to close |
| View feedback or retry | `Ctrl+Shift+I` or `Ctrl+R` | Open status actions or retry an empty or failed search. Text panels that support retry also use `Ctrl+R` |

The global shortcut also supports double-tapping a single key, such as `Ctrl+Ctrl`, `Space+Space`, `A+A`, or `F1+F1`. The presses must start within 350 ms of each other and each last at most 250 ms. The shortcut triggers on the second release. Use the same side for both presses of a modifier key. Holding the key or using another key or a mouse button between presses cancels the gesture. The key keeps its usual behavior and another app may also handle the same gesture.

## Install and run

- **Installer.** Run `MiniLauncher-Setup-windows-x64.exe`. Choose the installation folder and whether to create Start menu and desktop shortcuts. The installer uses portable mode by default and registers MiniLauncher in Windows Apps & features.
- **Portable ZIP.** Extract `MiniLauncher-Portable-windows-x64.zip` to a writable folder and run `mini-launcher.exe`.
- **Start with Windows.** Enable startup in Settings to register MiniLauncher for the current user without administrator access.

### Build locally

Use Windows 10 or 11 x64, the Rust MSVC toolchain, and Visual Studio C++ Build Tools.

```powershell
# Run the release build and close the previous local instance
.\dev.ps1 run -Release

# Build the launcher, settings app, plugins, and single-file installer
.\scripts\build-release.ps1

# Check compilation
.\dev.ps1 check
```

Cargo, `dev.ps1`, and the scripts use the same build directories.

| Directory | Contents |
| --- | --- |
| `target/debug/` | Debug binaries and cache |
| `target/release/` | Release binaries and cache, including plugins, Settings, and the installer |
| `target/packages/` | Installer, portable and plugin ZIPs, and runnable files under `unpacked/` |
| `target/package-staging/` | Temporary packaging files, cleaned up after each build |
| `target/test-fixtures/` | Test helper binaries |
| `artifacts/` | Test reports, screenshots, and isolated test data |

Release builds use the native Windows x64 MSVC toolchain and close running binaries from `target/release/` before building. Use `-OutputDirectory` with `build-release.ps1` or `restart-test-build.ps1` to change the package output location. `reinstall-plugins.ps1` defaults to `target/packages/unpacked/MiniLauncher/`.

If you still run MiniLauncher from `artifacts/release/` or `target/distribution/`, point `-InstallDirectory` at that installation. Keep its `data/` folder and `portable.toml` if you move to a new folder.

## License

MiniLauncher is licensed under **GPL-3.0-or-later**. See [LICENSE](LICENSE) and [COPYRIGHT](COPYRIGHT).

Third-party components retain their own licenses. See the [third-party notices](THIRD_PARTY_NOTICES.html) and [dependency license list](docs/dependency-licenses.csv). The notices are also available offline in Settings under About.

Release notes link to the public source and build scripts for the corresponding commit. See the [source build and distribution instructions](SOURCE_BUILD.md).
