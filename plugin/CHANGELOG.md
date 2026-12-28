# Changelog

## 0.3.0

- Upgraded to **Winc 0.4.0 Code Plugin (`type: "code"`)** with native `contributes.pages`:
  - Added dedicated **Sidebar** view (`where: "sidebar"`, `Cmd+Shift+Alt+P` / `Ctrl+Shift+Alt+P`) and **Standalone Tab Page** (`where: "tab"`, `Cmd+Shift+Alt+B` / `Ctrl+Shift+Alt+B` and Tab Bar button).
  - Implemented Rust `serve` JSON-RPC 2.0 server (`Content-Length` framed) driving native Winc `tree`, `input`, `button`, `box`, and syntax-highlighted `code` preview nodes with live badge updates (`winc/setBadge`) and automatic background file-change refresh.
  - Full bilingual (`zh-CN` / `en-US`) UI following Winc's active locale.
- Retained CLI commands, context menus, clipboard link copying, quick dialog, and terminal TUI panel; removed the legacy Problems panel sync workaround now superseded by native pages.

## 0.2.0

- Phase 2: Added interactive `ratatui` TUI panel (`open-tui` command, toolbar button, menu item, `Cmd+Shift+Alt+P` / `Ctrl+Shift+Alt+P` shortcut).
- Color-coded badges (`File`, `Snippet`, `Global`, `Comment`), responsive live code preview with highlighted target lines, fuzzy filtering, keyboard reordering, inline rename/comment creation, mouse click & double-click jump, clipboard copy, and automatic JSON change reload.

## 0.1.0

- Initial Phase 1 MVP: Rust CLI core, drift-resistant snippet relocation, Winc declarative plugin manifest, dynamic dialog manager, Problems panel sync, clipboard link formatting, and EN/ZH locales.
