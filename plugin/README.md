# File Ref Tags for Winc

Manage code references (files, code snippets, global unique snippets, and notes) with drift-resistant jump navigation and an interactive built-in terminal TUI panel inside Winc.

## Features

- **4 Color-Coded Reference Types**: Current File (Blue), File + Snippet (Pink), Global Snippet (Purple), and Comment (Green).
- **Interactive Built-in Terminal Panel (TUI)** (`Cmd+Shift+Alt+P` / `Ctrl+Shift+Alt+P` or Toolbar **Ref Panel**):
  - Responsive layout (side-by-side in bottom terminal, stacked in narrow pane) with live code context preview and highlighted target lines.
  - Real-time fuzzy filter (`/`), keyboard/mouse navigation & double-click jump (`Enter`), reorder (`J`/`K` or `Shift+↑/↓`), inline rename (`e`/`r`), add comment (`n`), copy link (`y`), delete (`d`), open storage JSON (`o`), and automatic reload when tags change externally.
- **Drift-Resistant Relocation**: Re-locates snippets automatically when line numbers shift, using nearby fast lookup, full-file + context matching, `.gitignore`-aware global workspace search, and safe fallback.
- **Quick Dialog & Problems Panel Sync**: Native dynamic dropdown dialog (`Cmd+Shift+Alt+T` / `Ctrl+Shift+Alt+T`) and one-click sync to Winc's Problems panel.
- **One-Click Copy Links** (`Cmd+Shift+Alt+C` / `Ctrl+Shift+Alt+C`): Supports `path-line`, `markdown`, `winc-uri`, and `snippet` formats.
- **Dual Storage Modes**: Workspace-shared `.winc/file-ref-tags.json` or private local config directory.
