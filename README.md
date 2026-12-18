# 鹿鸣 Luming

> 「呦呦鹿鸣，食野之苹。」—— 一款取自《诗经》的输入法。

面向 Windows 10/11 64 位系统的**极简、零冗余、100% 纯本地离线**开源中文拼音输入法，使用纯 Rust 双进程 TSF 架构开发。

## 核心特性

- **100% 纯离线零遥测**：无任何网络请求、无广告、无后台弹窗、无桌面悬浮状态栏（仅保留任务栏托盘图标）。
- **双进程隔离架构**：
  - `luming_tsf.dll`：超薄 64 位 Windows TSF COM 外壳，零外部运行时依赖，内嵌多尺寸应用图标资源，服务端重启或退出时自动降级透传按键，不拖垮宿主程序。
  - `Luming.exe`：本地后台引擎、多皮肤 Direct2D 极简横排候选窗、透明抗锯齿托盘图标，以及纯本地离线「鹿鸣小窗」（试打测试 + 常用语一键复制，双击 `Luming.exe` 直接唤出），支持 Per-Monitor V2 高 DPI 缩放与 Windows 深/浅色主题自动适配。
- **内置多皮肤系统**：默认保持无皮肤极简原生样式，首批内置 **星轨短信 · 轻奢幻想 (`star_rail`)**、**潮酷街机 · 敲敲 (`knock_knock`)**、**全息切角终端 · 边缘行者 (`cyber_hud`)** 三套皮肤，托盘右键一键热切换，候选窗、离线小窗与托盘图标同步联动。
- **开箱即用高质量开源词库**：基于开源 `rime-ice`（8105 字表 + 基础词库）编译为单一紧凑二进制文件 `base.dict`（~39.4 万词条，启动加载 ~50ms）。
- **贴合日常习惯**：
  - `Shift` 单击（或 `Ctrl+Space`）切换中/英文（组合键如 `Shift+A` 不误触发）。
  - **英文模式离线单词联想**：英文状态下输入字母实时提示高频日常与编程词汇，自动保留大小写；第 1 项保持原文不误改，按数字键 `2`~`5` 或 `Tab`+`Space` 一键补全。
  - 全拼为主，支持简拼（如 `srf` -> 输入法、`jttq` -> 今天天气）、整句 Viterbi 解码、分段选词。
  - 内置**小鹤双拼**与**自然码双拼**，可在任务栏托盘右键一键切换。
  - `Enter` 直接上屏原始英文字母；数字后输入 `.` 自动保持半角小数点。
  - 纯本地词频学习与自造词记忆（`%APPDATA%\Luming\user_dict.tsv`）。

## 快捷键一览

| 按键 | 作用 |
| :--- | :--- |
| `Shift`（单击） / `Ctrl+Space` | 切换中文 / 英文模式 |
| `Space` / `1`~`5` | 选中当前/第 N 个候选词 |
| `Enter` | 编码中直接上屏原始英文字母 |
| `-` / `=` 或 `PageUp` / `PageDown` | 候选词翻页 |
| `↑` / `↓` / `←` / `→` / `Tab` | 移动候选高亮 |
| `'`（单引号） | 手动切分音节（如 `xi'an` -> 西安） |
| `Backspace` | 删除拼音字母或撤销上一段已选词 |
| `Esc` | 取消当前输入 |

## 下载与安装

### 方式一：直接下载 Release 预编译包（推荐）

1. 前往 [Releases](https://github.com/stohox/Luming/releases) 下载最新版 `Luming-v1.0.0-win64.zip` 并解压。
2. 双击目录中的 **`install.bat`**（或执行 `powershell -ExecutionPolicy Bypass -File scripts\install.ps1`），按提示通过 UAC 管理员确认完成注册。
3. 按 `Win + Space`，选择 **`鹿鸣 Luming`** 即可开始打字！
4. 如需卸载，双击 **`uninstall.bat`**（或运行 `scripts\uninstall.ps1`）。

### 方式二：从源码自行构建

1. **构建产物**（将在 `dist/` 生成 `luming_tsf.dll`、`Luming.exe`、`base.dict`）：
   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts\build-dist.ps1
   ```
2. **安装并注册到系统**（会请求 UAC 管理员权限执行 `regsvr32` 并配置 UWP 权限）：
   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts\install.ps1
   ```
3. **切换到 鹿鸣 Luming**：按 `Win + Space`，选择 **`鹿鸣 Luming`** 即可开始打字！
4. **卸载**：
   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts\uninstall.ps1
   ```

## 配置与数据目录

- 配置文件：`%APPDATA%\Luming\config.toml`（可配置 `scheme`、`page_size`、`theme`、`skin`、`font_name`、`font_size`）
- 常用短语：`%APPDATA%\Luming\phrases.txt`（纯文本每行一条，供离线「鹿鸣小窗」一键复制）
- 用户词库：`%APPDATA%\Luming\user_dict.tsv`（纯文本 TSV，方便备份与迁移）
- 也可直接右键任务栏托盘 `中`/`英` 图标打开「鹿鸣小窗」、切换方案与皮肤或打开配置目录。
