# File Ref Tags for Winc

Manage code references (files, code snippets, global unique snippets, and notes) with drift-resistant jump navigation inside Winc.

## Features (Phase 1 MVP)

- **4 Reference Types**: Current File, File + Snippet, Global Snippet, and Comment.
- **Drift-Resistant Relocation**: Re-locates snippets automatically when line numbers shift, using nearby fast lookup, full-file + context matching, global workspace search, and safe fallback.
- **Multiple Navigation Views**:
  - Interactive **File Ref Tags** dialog (`Cmd+Shift+Alt+T` / `Ctrl+Shift+Alt+T` or Status Bar button) with live tag dropdown, jump, copy link, rename, reorder, delete, and storage viewer.
  - **Problems Panel Sync**: Push all tags with exact line ranges into Winc's native Problems panel for persistent click-to-jump browsing.
- **One-Click Copy Links** (`Cmd+Shift+Alt+C` / `Ctrl+Shift+Alt+C`): Supports `path-line`, `markdown`, `winc-uri`, and `snippet` formats.
- **Dual Storage Modes**: Workspace-shared `.winc/file-ref-tags.json` or private local config directory.
