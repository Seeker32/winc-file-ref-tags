# Changelog

## 0.3.1

- Streamlined UI entries around the native sidebar view:
  - Removed the legacy manager dialog (`Manage File Ref Tags (Dialog)`), its `Cmd+Shift+Alt+T` / `Ctrl+Shift+Alt+T` shortcut, and dialog-only dropdown commands.
  - Removed redundant right-click menu items (`Open Panel (TUI)`, `Open Sidebar`) so context menus stay focused on the 5 core add/copy actions.
  - Removed redundant toolbar and status bar buttons, standalone tab page, and legacy Problems panel sync command.
- Fixed wide-sidebar `tree` / search input alignment and button label visibility in the native sidebar view.
- Fixed macOS arm64 binary rebuilds via atomic file replacement in `scripts/build.sh`.

## 0.3.0

- Upgraded to **Winc 0.4.0 Code Plugin (`type: "code"`)** with native `contributes.pages`:
  - Added dedicated **Sidebar** view (`where: "sidebar"`, `Cmd+Shift+Alt+P` / `Ctrl+Shift+Alt+P`).
  - Implemented Rust `serve` JSON-RPC 2.0 server (`Content-Length` framed) driving native Winc `tree`, `input`, `button`, `box`, and syntax-highlighted `code` preview nodes with live badge updates (`winc/setBadge`) and automatic background file-change refresh.
  - Full bilingual (`zh-CN` / `en-US`) UI following Winc's active locale.

## 0.2.0

- Phase 2: Added interactive `ratatui` TUI panel (`open-tui` command, toolbar button, menu item, `Cmd+Shift+Alt+P` / `Ctrl+Shift+Alt+P` shortcut).
- Color-coded badges (`File`, `Snippet`, `Global`, `Comment`), responsive live code preview with highlighted target lines, fuzzy filtering, keyboard reordering, inline rename/comment creation, mouse click & double-click jump, clipboard copy, and automatic JSON change reload.

## 0.1.0

- Initial Phase 1 MVP: Rust CLI core, drift-resistant snippet relocation, Winc declarative plugin manifest, dynamic dialog manager, Problems panel sync, clipboard link formatting, and EN/ZH locales.
