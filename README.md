# ZenIME（轻音输入法）

面向 Windows 10/11 64 位系统的**极简、零冗余、100% 纯本地离线**开源中文拼音输入法，使用纯 Rust 双进程 TSF 架构开发。

## 核心特性

- **100% 纯离线零遥测**：无任何网络请求、无广告、无后台弹窗、无桌面悬浮状态栏（仅保留任务栏托盘图标）。
- **双进程隔离架构**：
  - `ime_tsf.dll`：超薄 64 位 Windows TSF COM 外壳，零外部运行时依赖，服务端重启或退出时自动降级透传按键，不拖垮宿主程序。
  - `ime_server.exe`：本地后台引擎与 Direct2D 极简横排候选窗，支持 Per-Monitor V2 高 DPI 缩放与 Windows 深/浅色主题自动适配。
- **开箱即用高质量开源词库**：基于开源 `rime-ice`（8105 字表 + 基础词库）编译为单一紧凑二进制文件 `base.dict`（~39.4 万词条，启动加载 ~50ms）。
- **贴合日常习惯**：
  - `Shift` 单击切换中/英文（组合键如 `Shift+A` 不误触发）。
  - 全拼为主，支持简拼（如 `srf` -> 输入法、`jttq` -> 今天天气）、整句 Viterbi 解码、分段选词。
  - 内置**小鹤双拼**与**自然码双拼**，可在任务栏托盘右键一键切换。
  - `Enter` 直接上屏原始英文字母；数字后输入 `.` 自动保持半角小数点。
  - 纯本地词频学习与自造词记忆（`%APPDATA%\ZenIme\user_dict.tsv`）。

## 快捷键一览

| 按键 | 作用 |
| :--- | :--- |
| `Shift`（单击） | 切换中文 / 英文模式 |
| `Space` / `1`~`5` | 选中当前/第 N 个候选词 |
| `Enter` | 编码中直接上屏原始英文字母 |
| `-` / `=` 或 `PageUp` / `PageDown` | 候选词翻页 |
| `↑` / `↓` / `←` / `→` / `Tab` | 移动候选高亮 |
| `'`（单引号） | 手动切分音节（如 `xi'an` -> 西安） |
| `Backspace` | 删除拼音字母或撤销上一段已选词 |
| `Esc` | 取消当前输入 |

## 安装与试用

1. **构建产物**（已在 `dist/` 生成 `ime_tsf.dll`、`ime_server.exe`、`base.dict`）：
   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts\build-dist.ps1
   ```
2. **安装并注册到系统**（会请求 UAC 管理员权限执行 `regsvr32` 并配置 UWP 权限）：
   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts\install.ps1
   ```
3. **切换到 ZenIME**：按 `Win + Space`，选择 **`ZenIME 轻音输入法`** 即可开始打字！
4. **卸载**：
   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts\uninstall.ps1
   ```

## 配置与数据目录

- 配置文件：`%APPDATA%\ZenIme\config.toml`（可配置 `scheme`、`page_size`、`theme`、`font_name`、`font_size`）
- 用户词库：`%APPDATA%\ZenIme\user_dict.tsv`（纯文本 TSV，方便备份与迁移）
- 也可直接右键任务栏托盘 `中`/`英` 图标切换方案或打开配置目录。
