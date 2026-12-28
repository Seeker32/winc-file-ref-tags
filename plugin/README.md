# File Ref Tags for Winc

Manage code references (files, code snippets, global unique snippets, and notes) with drift-resistant jump navigation and a native **Winc 0.4.0** sidebar view.

## Features

- **Native Sidebar View (`winc >= 0.4.0`)**:
  - **Sidebar (`Cmd+Shift+Alt+P` / `Ctrl+Shift+Alt+P`)** rendered natively by Winc via JSON-RPC (`winc/render`).
  - Live search filter, category filter pills (`All`, `File`, `Snippet`, `Global`, `Note`), native `tree` list with type icons and live count badge, syntax-highlighted `code` preview, double-click/Enter jump, reorder (`↑`/`↓`), inline rename & comment creation, delete confirmation, copy link, open backing JSON, and automatic reload whenever tags change externally.
- **4 Reference Types**: Current File, File + Snippet, Global Snippet, and Comment.
- **Drift-Resistant Relocation**: Re-locates snippets automatically when line numbers shift, using nearby fast lookup, full-file + context matching, `.gitignore`-aware global workspace search, and safe fallback.
- **One-Click Copy Links** (`Cmd+Shift+Alt+C` / `Ctrl+Shift+Alt+C`): Supports `path-line`, `markdown`, `winc-uri`, and `snippet` formats.
- **Dual Storage Modes**: Workspace-shared `.winc/file-ref-tags.json` or private local config directory.
