# Winc 代码引用与跳转插件（File Ref Tags）方案评估与架构设计

> 对标项目：[LiRenTech/file-ref-tags](https://github.com/LiRenTech/file-ref-tags)（VS Code 扩展）  
> 目标平台：[DEEIX-AI/Winc](https://github.com/DEEIX-AI/Winc)（Rust + CPUI 原生轻量代码编辑器）  
> 验证基线：`winc 0.3.1030` + 官方 `https://winc.si/schema/plugin.schema.json`（`manifestVersion: 1`）

---

## 1. 背景与核心结论

### 1.1 目标需求
在 Winc 编辑器中实现类似 VS Code 扩展 `file-ref-tags` 的代码引用书签与跳转工具，解决大型项目阅读与调试时频繁跨文件来回跳转的问题：
- 将关键文件、代码片段、全局唯一片段与阅读备注加入引用集合；
- 代码修改导致行号变化后仍能精准重定位；
- 支持可视化浏览、分类着色、排序、编辑、删除与一键跳转；
- 支持复制标准化引用链接到剪贴板，便于文档记录与分享。

### 1.2 核心评估结论
- **完全可行，但无法 1:1 复刻 VS Code 原生侧边栏 `TreeView`**：
  - Winc 当前正式支持的插件形态为 **声明式插件（`manifestVersion: 1`, `type: "declarative"`）**，无 `views` / `panels` 贡献点。
  - 支持自定义侧边栏/底栏交互面板的 **Code Plugins（[DEEIX-AI/Winc#1220](https://github.com/DEEIX-AI/Winc/issues/1220)，进程隔离 + JSON-RPC）** 仍处于 Open / 规划阶段。
- **推荐落地方案**：采用 **「解耦核心引擎（Rust 单二进制 CLI） + Winc 声明式插件外壳 + 内置终端 TUI 面板」（方案 B1）**。
  - 既能基于当前 `winc 0.3.1030` 立即提供接近原生侧栏的完整体验（窗口内彩色列表、模糊搜索、排序编辑、回车瞬跳），
  - 又在架构上将核心逻辑与 UI 解耦，待未来 Winc Code Plugins (#1220) 发布后，只需增加一层 JSON-RPC 适配即可平滑升级为原生侧边栏面板。

---

## 2. 本机实测与 Winc 平台能力验证

以下结论均基于本机 `winc 0.3.1030`、`Info.plist`、官方 `plugin.schema.json`（1862 行）以及 `winc plugin check / pack` PoC 实测验证。

### 2.1 CLI 跳转与桌面集成
- **精准跳转与行范围选中**：`winc file:line[:col]` 原生支持**行范围语法 `winc file:10-20`**（非常适合选中多行代码片段跳转），同时支持 `-g / --goto` 与远程 `winc ssh://host/file:line[:col]`。
- **默认复用已有窗口**：直接调用 `winc <file>:<start>-<end>` 会自动 hand off 给当前已运行的 Winc 实例（仅显式传 `-n / --new-instance` 时才启动新进程）。
- **URL Scheme 注册**：`/Applications/winc.app/Contents/Info.plist` 中已声明 `CFBundleURLSchemes: ["winc"]`（具体深链路由格式待 GUI 实测确认）。
- **开发加载与校验**：官方提供 `winc plugin new / check / pack` CLI，并支持在 Winc 中通过 `Settings → Plugins → Add Plugin → Load Development Plugin` 直接加载本地目录热调试。

### 2.2 `plugin.json`（v1 声明式插件）已验证可用能力
已构造完整 PoC 清单并通过 `winc plugin check`（`0 errors, 0 warnings`）和 `winc plugin pack` 打包验证：

| 能力项 | Schema 字段 / 用法 | 实测结论与用途 |
| :--- | :--- | :--- |
| 插件内嵌可执行文件 | `permissions: [{ "kind": "process", "command": "${plugin:dir}/..." }]` | 最小权限模型，无需申请全局 `"process"` 权限，可直接随插件打包脚本或编译产物 |
| 无损传递多行选区 | `"in": "background"`, `"stdin": "selection"` + `${file:path}`, `${selection:startLine/startColumn/endLine/endColumn}`, `${project:root}` | 多行代码片段直接走标准输入，无 shell 转义或换行截断问题 |
| 动态标签下拉选择器 | `contributes.inputs`（`type: "choice"` + `discover.command`） | 每次打开实时调用命令，按 `value\tlabel` 输出选项，适合快速选标签跳转 |
| 多按钮管理弹窗 | `contributes.dialogs`（`fields` + `footer.left` + 最多 6 个 `footer.right` 按钮） | 可整合标签选择、标题输入及「跳转 / 复制链接 / 删除 / 打开 TUI」等操作 |
| 原生 UI 入口与图标 | `menus`（`file`/`folder`/`tab`/`editor`/`selection`/`project`）、`buttons`（`tabBar`/`statusBar`/`toolbar`）、`keybindings` | 内置图标包含 `winc:tag`、`winc:link`、`winc:list`、`winc:copy` 等 |
| Problems 面板行范围映射 | `problemPatterns`（支持 `file`/`line`/`column`/`endLine`/`endColumn`/`severity`/`message`） | 可一键将全部标签同步至原生 Problems 面板实现点击跳转 |
| 剪贴板与固定文件打开 | `"output": "clipboard"` / `"output": { "to": "open", "path": ".winc/file-ref-tags.json" }` | 一键复制引用链接到剪贴板；一键打开底层 JSON 存储文件 |
| 内置终端交互 | `"in": "terminal"` | 可直接在 Winc 窗口内部终端启动彩色交互式 TUI 管理面板 |

### 2.3 硬约束与实测避坑点
1. **无原生自定义侧边栏 TreeView**：`contributes` 仅支持 `themes`、`languages`、`grammarFragments`、`settings`、`inputs`、`languageServers`、`debuggers`、`formatters`、`fixers`、`snippets`、`keybindings`、`commands`、`menus`、`buttons`、`dialogs`，无自定义侧栏视图。
2. **`output: "open"` 不能从 stdout 动态读取目标路径（实测坑点）**：`winc plugin check` 强制要求 `"output.path"` 为静态/模板路径。因此**动态计算行号后的跳转必须由 CLI/脚本直接执行 `winc <abs_path>:<startLine>-<endLine>`**，不能依赖 `output: "open"`。
3. **无插件级 `UriHandler` API**：Winc 插件无法直接拦截自定义协议参数（如 `vscode://lirentech.file-ref-tags?...`）；若需跨应用片段级深链跳转，需实测原生 `winc://` 能力或额外注册 OS 级协议处理器（如 `winc-ref://`）。

---

## 3. 功能对齐矩阵（`file-ref-tags` vs Winc）

| `file-ref-tags` 能力 | 覆盖方式 | 还原度 |
| :--- | :--- | :--- |
| 添加当前文件（`File`） | 右键菜单 / 快捷键 → CLI 写入 JSON | 100% |
| 添加文件 + 代码片段（`File + Snippet`） | 选区右键菜单（`stdin: "selection"`）→ 记录路径 + 行列 + 片段 + 上下文锚点 | 100% |
| 添加全局代码片段（`Global Snippet`） | 选区右键菜单 → 仅记录全局唯一片段，跳转时全工作区检索 | 100% |
| 添加用户评论（`Comment`） | `inputs` 弹窗输入备注 → 写入 JSON | 100% |
| 点击跳转到精确代码位置（抗行号漂移） | 动态下拉弹窗 / Problems 面板 / 内置终端 TUI → 重定位后调 `winc file:start-end` | ~95% |
| 分类颜色区分、编辑标题、删除、排序 | 内置终端彩色 TUI（键盘排序/编辑/过滤）+ 原生 `dialog` 快捷操作 | ~85%–90% |
| 打开存储 JSON 文件（Show Storage Location） | `"output": { "to": "open", "path": ".winc/file-ref-tags.json" }` | 100% |
| 复制引用链接（快捷键 `Cmd+Shift+Opt+C` 等） | `"output": "clipboard"`，支持路径+行号 / Markdown / 协议链接多种格式 | 100% |
| 外部软件点击链接跳回编辑器 | 第二阶段：复用 `winc://` 或注册轻量 OS 协议处理器 `winc-ref://` | 可扩展 |

---

## 4. 候选方案对比评估

| 维度 | 方案 A：纯声明式插件 + CLI（MVP） | 方案 B1：声明式插件 + 内置终端 TUI（推荐） | 方案 B2：声明式插件 + 独立轻量 GUI 伴随窗 | 方案 C：自定义轻量 LSP 辅助 |
| :--- | :--- | :--- | :--- | :--- |
| **交互形态** | 右键菜单 + 原生 `dialog` 动态下拉跳转 + Problems 面板列表 | 方案 A 全部能力 + Winc **内置终端**彩色 TUI（Rust `ratatui`） | 方案 A 全部能力 + 独立悬浮小窗（Tauri / 本地 Web），支持鼠标拖拽 | 在注释 / Markdown 中写 `@ref(...)`，走 LSP `Go to Definition` / Hover |
| **体验还原度** | ~70%（无专属常驻列表与排序） | **~85%–90%**（留在本窗口内，支持彩色分类、搜索、排序、回车瞬跳） | **~95%+**（完整还原卡片与鼠标拖拽） | 定位偏文内引用，非书签面板 |
| **窗口融合度** | 100% 原生 | 留在 Winc 内置终端面板，不切窗口 | 需管理第二个窗口，多项目切换同步较繁琐 | 100% 原生 |
| **开发成本** | 低（1–2 天） | **中（3–5 天，单二进制零依赖）** | 较高（需维护 GUI 前端与窗口联动） | 中（需实现 LSP，仍缺管理面板） |
| **分发与维护** | 极高（可进 Winc 插件体系） | **高（直接随插件打包或 `requires` 安装）** | 低（独立 App 安装包重） | 较高 |
| **对接 #1220 成本** | 极低 | **极低（Core 引擎零改动复用）** | 中 | 可作为正交能力并存 |

---

## 5. 推荐架构与详细技术设计（方案 B1）

### 5.1 分层架构

```text
┌────────────────────────────────────────────────────────────────┐
│                  Winc Declarative Plugin Shell                 │
│  plugin.json: menus / buttons / keybindings / inputs / dialogs │
│  - 添加 4 类引用（stdin 传选区）       - 一键复制链接到剪贴板    │
│  - dialog 动态下拉极速跳转            - 同步到 Problems 面板     │
│  - 一键打开存储 JSON                  - 在内置终端启动 TUI 面板  │
└───────────────────────────────┬────────────────────────────────┘
                                │ CLI args / stdin / stdout
┌───────────────────────────────▼────────────────────────────────┐
│             Core Binary: winc-file-ref-tags (Rust)             │
│  ┌─────────────┐ ┌──────────────┐ ┌────────────┐ ┌───────────┐ │
│  │   Storage   │ │   Locator    │ │   Jumper   │ │ TUI Panel │ │
│  │ JSON 读写/  │ │ 抗行号漂移    │ │ 调用 winc  │ │ ratatui   │ │
│  │ 共享&私有双 │ │ 多级重定位 + │ │ file:s-e   │ │ 彩色分类/ │ │
│  │ 模式隔离    │ │ 全局快速检索 │ │ 复用窗口   │ │ 筛选/排序 │ │
│  └─────────────┘ └──────────────┘ └────────────┘ └───────────┘ │
│  ┌───────────────────────────────────────────────────────────┐ │
│  │ (预留) JSON-RPC Server Adapter -> 对接 Winc Issue #1220    │ │
│  └───────────────────────────────────────────────────────────┘ │
└────────────────────────────────────────────────────────────────┘
```

### 5.2 技术栈选型
- **核心语言：Rust**（本机已安装 `rustc` / `cargo 1.100.1`）：
  - 与 Winc 理念一致，毫秒级冷启动，无 Node/Python 运行时依赖；
  - `ignore` + `memchr` 可实现极速、遵守 `.gitignore` 的全局代码片段搜索；
  - `ratatui` + `crossterm` 可构建高质量终端 TUI（支持彩色标签徽章、实时模糊过滤、快捷键排序与重命名）；
  - 单二进制可直接按平台置于插件目录 `${plugin:dir}/bin/` 下或通过 `requires` 安装。

### 5.3 数据存储设计

#### 双存储模式（通过插件 `settings.storageMode` 切换）
1. **工作区共享模式（默认：`workspace`）**：存储于 `${project:root}/.winc/file-ref-tags.json`，可提交 Git，适合团队代码导览（Code Tour）和项目交接。
2. **个人私有模式（`local`）**：存储于系统用户配置目录（如 `~/.config/winc-file-ref-tags/<workspace-hash>.json`），不污染项目 Git 状态。

#### JSON 数据结构示例
```json
{
  "version": 1,
  "tags": [
    {
      "id": "t_01j9x7k2m4",
      "kind": "file-snippet",
      "title": "JWT 校验入口",
      "relativePath": "src/auth/middleware.rs",
      "startLine": 42,
      "startColumn": 1,
      "endLine": 48,
      "endColumn": 2,
      "snippet": "pub fn verify_token(token: &str) -> Result<Claims, AuthError> {",
      "contextBefore": "// Verify incoming bearer token",
      "contextAfter": "    let decoded = decode::<Claims>(",
      "createdAt": "2026-12-25T10:00:00Z",
      "updatedAt": "2026-12-25T10:00:00Z"
    },
    {
      "id": "t_01j9x7m9q1",
      "kind": "global-snippet",
      "title": "全局错误码定义",
      "snippet": "enum GlobalErrorCode",
      "createdAt": "2026-12-25T10:05:00Z",
      "updatedAt": "2026-12-25T10:05:00Z"
    },
    {
      "id": "t_01j9x7n3p8",
      "kind": "comment",
      "title": "注意：先看 auth 再看 session 刷新链路",
      "createdAt": "2026-12-25T10:06:00Z",
      "updatedAt": "2026-12-25T10:06:00Z"
    }
  ]
}
```

### 5.4 抗行号漂移定位算法（Locator）
点击或选中某条引用跳转时，按以下 4 级优先级计算最新目标位置：
1. **邻近快速命中**：检查 `relativePath` 中 `[startLine - 5, startLine + 5]` 范围内是否存在精确匹配的 `snippet`（O(1) 局部读取）。
2. **文件内重定位**：在目标文件全文搜索 `snippet`（先精确匹配，再忽略首尾空白匹配）；若命中多处，优先选取 `contextBefore` / `contextAfter` 匹配度最高、或距离旧 `startLine` 最近的一处，并自动回写更新 `startLine` / `endLine`。
3. **全局片段搜索（`global-snippet`）**：按 `.gitignore` 规则遍历工作区（Rust `ignore` crate），定位全局唯一匹配的文件与行范围；若出现多个候选，在 TUI / 弹窗中提示选择。
4. **优雅兜底**：文件存在但代码已大幅修改找不到片段时，回退跳转到上次记录的 `startLine` 并通过通知提示用户片段已变更。

最终跳转命令：
- 单文件引用（`file`）：`winc <abs_path>`
- 单行定位：`winc <abs_path>:<line>:<col>`
- 多行片段定位：`winc <abs_path>:<startLine>-<endLine>`

### 5.5 CLI 子命令规划
| 子命令 | 触发场景 | 说明 |
| :--- | :--- | :--- |
| `add-file` | 文件/标签/编辑器右键菜单 | 添加当前文件引用 |
| `add-snippet` | 选区右键菜单（`stdin: selection`） | 添加文件 + 代码片段引用 |
| `add-global` | 选区右键菜单（`stdin: selection`） | 添加全局代码片段引用 |
| `add-comment` | 菜单 / 弹窗 | 添加纯文本备注条目 |
| `list-choices` | `inputs.selectedTag.discover.command` | 输出 `id\t[Type] title (path:line)` 供 Winc 动态下拉框渲染 |
| `list-problems` | 命令 + `problemPattern` | 输出 `path:sLine:sCol-eLine:eCol: info: [Type] title` 供 Problems 面板点击跳转 |
| `jump <id>` | 弹窗 / 快捷跳转 / TUI | 重定位并执行 `winc <abs_path>:<start>-<end>` |
| `copy-link` | 快捷键 / 菜单（`output: clipboard`） | 输出可配置格式的引用链接到 stdout（由 Winc 写入剪贴板） |
| `rename / move / delete` | 弹窗 / TUI | 修改标题、调整顺序、删除条目 |
| `tui` | Toolbar 按钮（`in: terminal`） | 启动彩色交互式管理面板 |

### 5.6 内置终端 TUI 面板交互设计（`ratatui`）
- **颜色区分（沿用 `file-ref-tags` 视觉心智）**：
  - `File`：蓝色徽章
  - `File + Snippet`：洋红/粉色徽章
  - `Global Snippet`：紫色徽章
  - `Comment`：绿色徽章
- **底部预览区**：选中任意条目时实时展示对应代码片段上下文预览（无需跳转即可先看代码）。
- **高频快捷键**：
  - `↑/↓` 或 `j/k`：上下移动
  - `Enter`：立即定位并调用 `winc` 跳转（TUI 保持打开，方便连续浏览）
  - `/`：实时模糊过滤（匹配标题、路径、代码片段）
  - `Shift+↑/↓` 或 `K/J`：上下调整条目顺序（替代拖拽排序）
  - `e` / `r`：编辑标题/备注
  - `y`：复制引用链接到剪贴板
  - `d`：删除条目（带确认）
  - `q`：退出面板

---

## 6. 建议目录结构

```text
/Users/program/file-tags
├── docs/
│   └── proposal.md              # 本方案文档
├── core/                        # Rust 核心工程（CLI + TUI）
│   ├── Cargo.toml
│   └── src/
│       ├── main.rs              # CLI 参数路由
│       ├── model.rs             # Tag 数据模型与 JSON 序列化
│       ├── storage.rs           # workspace / local 双存储管理
│       ├── locator.rs           # 抗行号漂移定位与全局搜索
│       ├── jump.rs              # 调用 winc CLI 跳转
│       ├── link.rs              # 引用链接格式化
│       └── tui.rs               # ratatui 内置终端面板
└── plugin/                      # Winc 声明式插件目录（可直接被 Winc 加载与 pack）
    ├── plugin.json              # 插件清单（已通过 winc plugin check 校验）
    ├── locales/
    │   ├── en-US.json
    │   └── zh-CN.json
    ├── bin/                     # 构建后放入对应平台二进制
    ├── README.md
    └── CHANGELOG.md
```

---

## 7. 分阶段实施路线图

- **Phase 1 — MVP 核心闭环（预计 1–2 天）**
  - 完成 Rust Core：`model` / `storage` / `locator` / `jump` / `link` 及全部 CLI 子命令；
  - 完成 `plugin/` 声明式清单（菜单、按钮、快捷键、`dialog` 动态下拉跳转、Problems 面板输出、复制链接、打开 JSON 存储）并通过 `winc plugin check`；
  - 在本机 Winc 中通过 *Load Development Plugin* 完成端到端实测。
- **Phase 2 — 内置终端 TUI 面板（预计 2–3 天）**
  - 集成 `ratatui` 彩色列表、代码上下文预览、实时模糊过滤、键盘排序、重命名与删除、回车连续跳转；
  - 监听 JSON 文件变化自动刷新（在编辑器右键新增标签时 TUI 实时可见）。
- **Phase 3 — 跨应用深链与打包发布（按需）**
  - 实测 `winc://` 原生 URL Scheme 支持能力；若不支持自定义参数，提供可选的 OS 级 `winc-ref://` 协议注册工具；
  - 完善中英文 locale、文档与跨平台构建脚本，使用 `winc plugin pack` 输出可分发 `.zip`。
- **Phase 4 — 面向未来升级（Winc Issue #1220 落地后）**
  - 为 `core/` 新增 JSON-RPC 适配层，直接将现有 Storage / Locator / Tag 列表渲染到 Winc 原生 Sidebar Panel，支持鼠标拖拽排序。

---

## 8. 实施前待确认项

1. **核心语言**：直接用 **Rust**（推荐，单二进制 + 内嵌 TUI），还是先用 Python / Node 快速验证纯 CLI 流程？
2. **首版范围**：是否 **Phase 1 + Phase 2 一次交付**（含内置终端 TUI），还是先只做 Phase 1 MVP 跑通 Winc 实际交互再迭代 TUI？
3. **默认存储位置**：默认优先使用工作区 `.winc/file-ref-tags.json`（便于团队共享），还是默认用户本地目录（不污染仓库）？
