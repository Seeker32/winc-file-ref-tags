# Winc File Ref Tags

Winc 编辑器的代码引用书签与防漂移精准跳转插件（对标 VS Code 的 [LiRenTech/file-ref-tags](https://github.com/LiRenTech/file-ref-tags)）。

设计文档见 [docs/proposal.md](docs/proposal.md)。

## 构建与在 Winc 中加载

```bash
./scripts/build.sh --pack
```

1. **开发模式加载（推荐）**：在 Winc 中打开 `Settings → Plugins → Add Plugin → Load Development Plugin`，选择本仓库的 `plugin/` 目录。
2. **离线包安装**：安装打包产物 `dist/local.file-ref-tags-0.2.0.zip`。

## 常用快捷键（macOS / Windows & Linux）

- `Cmd+Shift+Alt+P` / `Ctrl+Shift+Alt+P`：打开内置终端彩色 TUI 引用面板（支持代码预览、搜索、排序、重命名、回车/双击跳转、自动热刷新）
- `Cmd+Shift+Alt+A` / `Ctrl+Shift+Alt+A`：添加当前文件 + 选中代码片段
- `Cmd+Shift+Alt+T` / `Ctrl+Shift+Alt+T`：打开快捷引用管理弹窗
- `Cmd+Shift+Alt+C` / `Ctrl+Shift+Alt+C`：复制当前位置引用链接到剪贴板
