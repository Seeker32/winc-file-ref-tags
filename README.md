# Winc File Ref Tags

Winc 0.4+ 编辑器的代码引用书签与防漂移精准跳转插件（对标 VS Code 的 [LiRenTech/file-ref-tags](https://github.com/LiRenTech/file-ref-tags)），支持原生侧边栏与独立标签页。

设计文档见 [docs/proposal.md](docs/proposal.md)。

## 构建与在 Winc 中加载

需要 **Winc >= 0.4.0**。

```bash
./scripts/build.sh --pack
```

1. **开发模式加载（推荐）**：在 Winc 中打开 `Settings → Plugins → Add Plugin → Load Development Plugin`，选择本仓库的 `plugin/` 目录（如已加载旧版，重新加载/重启 Winc 即可生效）。
2. **离线包安装**：安装打包产物 `dist/local.file-ref-tags-0.3.0.zip`。

## 常用快捷键（macOS / Windows & Linux）

- `Cmd+Shift+Alt+P` / `Ctrl+Shift+Alt+P`：打开原生**侧边栏**引用标签视图（支持实时搜索、分类筛选、语法高亮代码预览、双击/点击防漂移跳转、排序、行内改名与添加备注、自动热刷新）
- `Cmd+Shift+Alt+B` / `Ctrl+Shift+Alt+B`：打开**独立标签页**全宽引用面板（也可直接点击标签栏按钮打开）
- `Cmd+Shift+Alt+A` / `Ctrl+Shift+Alt+A`：添加当前文件 + 选中代码片段
- `Cmd+Shift+Alt+T` / `Ctrl+Shift+Alt+T`：打开快捷引用管理弹窗
- `Cmd+Shift+Alt+C` / `Ctrl+Shift+Alt+C`：复制当前位置引用链接到剪贴板
