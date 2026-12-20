# 鹿鸣 Luming

> 「呦呦鹿鸣，食野之苹。」—— 一款取自《诗经》的输入法。

面向 Windows 10/11 64 位系统的**极简、零冗余、100% 纯本地离线**开源中文拼音输入法，使用纯 Rust 双进程 TSF 架构开发。

## 核心特性

- **100% 纯离线零遥测**：无任何网络请求、无广告、无后台弹窗、无桌面悬浮状态栏（仅保留任务栏托盘图标）。
- **双进程隔离架构**：
  - `luming_tsf.dll` / `luming_tsf32.dll`：超薄 64 / 32 位 Windows TSF COM 外壳，零外部运行时依赖，内嵌多尺寸应用图标资源，服务端重启或退出时自动降级透传按键，不拖垮宿主程序。32 位外壳让 WPS 等 32 位应用也能正常出候选窗（32 位进程无法加载 64 位 TIP DLL）。
  - `Luming.exe`：本地后台引擎、多皮肤 Direct2D 极简横排候选窗、透明抗锯齿托盘图标，以及纯本地离线「鹿鸣小窗」（试打测试 + 常用语一键复制，双击 `Luming.exe` 直接唤出），支持 Per-Monitor V2 高 DPI 缩放与 Windows 深/浅色主题自动适配。
- **内置多皮肤系统**：默认保持无皮肤极简原生样式，首批内置 **星轨短信 · 轻奢幻想 (`star_rail`)**、**潮酷街机 · 敲敲 (`knock_knock`)**、**全息切角终端 · 边缘行者 (`cyber_hud`)** 三套皮肤，托盘右键一键热切换，候选窗、离线小窗与托盘图标同步联动。
- **开箱即用高质量开源词库**：基于开源 `rime-ice`（8105 字表 + 基础词库）与 `chinese-xinhua` 成语数据（MIT）编译为单一紧凑二进制文件 `base.dict`（~41.6 万词条，含 2.1 万条补充成语，启动加载 ~50ms）。
- **贴合日常习惯**：
  - `Shift` 单击（或 `Ctrl+Space`）切换中/英文（组合键如 `Shift+A` 不误触发）。
  - **英文模式离线单词联想**：英文状态下输入字母实时提示高频日常与编程词汇，自动保留大小写；第 1 项保持原文不误改，按数字键 `2`~`5` 或 `Tab`+`Space` 一键补全。
  - 全拼为主，支持简拼（如 `srf` -> 输入法、`jttq` -> 今天天气）、整句 Viterbi 解码、分段选词。
  - 内置**小鹤双拼**与**自然码双拼**，可在任务栏托盘右键一键切换。
  - `Enter` 直接上屏原始英文字母；数字后输入 `.` 自动保持半角小数点。
  - 纯本地词频学习与自造词记忆（`%APPDATA%\Luming\user_dict.tsv`）；**只有显式选中非首位候选才计入学习**，首位直接上屏不再形成错误词的正反馈。
  - **N-best 整句候选**：Viterbi 次优路径一并给出 2~3 条完整整句，长句不必逐词选。
  - **输入小工具**：`v` + 算式直接算结果、`rq`/`sj`/`xq` 出本地日期/时间/星期、网址与邮箱自动原样直通、自定义快捷短语。
  - **带调拼音输入**：`v` + 数字标调拼音（如 `vbei3jing1` → `běijīng`）实时自动标调，遵循「有 a 不放过，没 a 找 o、e，i、u 并列标在后」；`v` 代 `ü`（`vnv3` → `nǚ`），`5`/`0` 为轻声不标调，优先输出 Unicode 预组合字符。空格/回车上屏，候选窗第 2 项为不带调版本。
  - **候选词完全可控**：`Ctrl+数字` 删词、`Ctrl+0` 置顶、`Ctrl+Backspace` 撤销删除，全部为纯本地 TSV 文本。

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
| `v` + 算式（如 `v1+2*3`） | 候选窗直接给出计算结果 |
| `v` + 数字标调拼音（如 `vbei3jing1`） | 输入带声调拼音字母，`1`~`4` 四声、`5`/`0` 轻声、`'` 隔音 |
| `rq` / `sj` / `xq` | 快捷输入本地日期 / 时间 / 星期 |
| `[` / `]` | 以词定字：取当前候选词的首字 / 末字 |
| `Ctrl+1`~`Ctrl+9` | 删除对应编号的候选词（写入屏蔽表） |
| `Ctrl+0` | 置顶 / 取消置顶当前高亮候选 |
| `Ctrl+Backspace` | 撤销上一次候选词删除 |

## 下载与安装

### 方式一：图形化单文件安装程序（推荐）

1. 前往 [Releases](https://github.com/stohox/Luming/releases/latest) 下载 **`Luming-Setup-v1.2.2-x64.exe`**。
2. 直接双击运行（确认 UAC 权限），点击 **「一键安装」**，自动完成注册、UWP 权限配置与开机静默自启。
3. 按 `Win + Space` 选择 **`鹿鸣 Luming`** 即可开始打字！
4. **日后升级**：
   - 平时 100% 零后台联网；右键任务栏托盘图标点击 **「检查更新…」** 可主动检查 GitHub 新版本并一键下载覆盖升级（完整保留个人词库与配置，自动处理被占用的 DLL 无需重启）。
   - 也可直接下载新版 `Luming-Setup-v*.exe` 双击覆盖升级。
5. **正规卸载**：直接在 Windows **「设置 → 应用 → 已安装的应用」** 中搜索 `鹿鸣 Luming` 卸载即可（默认保留个人词库与配置，可勾选一并清理）。

### 方式二：从源码自行构建

1. **构建核心产物与单文件安装程序**（将在 `dist/` 生成 `luming_tsf.dll`、`luming_tsf32.dll`、`Luming.exe`、`base.dict` 与 `Luming-Setup-v1.2.2-x64.exe`）：
   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts\build-dist.ps1
   ```
   32 位 TSF 外壳是**可选构建依赖**：需要 `rustup target add i686-pc-windows-gnu`，并把 mingw-w64 i686 工具链目录写入环境变量 `LUMING_MINGW32_DIR`（该目录下需有 `bin\i686-w64-mingw32-gcc.exe`），或直接指定 `CARGO_TARGET_I686_PC_WINDOWS_GNU_LINKER`。缺少该工具链时脚本会复用已有的 `dist\luming_tsf32.dll`，否则只构建 64 位版（32 位应用不支持）。
2. **安装并注册**：双击 `dist\Luming-Setup-v1.2.2-x64.exe`（或执行 `powershell -ExecutionPolicy Bypass -File scripts\install.ps1`）。安装器会分别用 `System32` 与 `SysWOW64` 的 `regsvr32` 注册两种位数的 COM 外壳，卸载时同样双位数注销。

## 配置与数据目录

- 配置文件：`%APPDATA%\Luming\config.toml`（可配置 `scheme`、`page_size`、`theme`、`skin`、`font_name`、`font_size`）
- 常用短语：`%APPDATA%\Luming\phrases.txt`（纯文本每行一条，供离线「鹿鸣小窗」一键复制）
- 用户词库：`%APPDATA%\Luming\user_dict.tsv`（纯文本 TSV，方便备份与迁移）
- 自定义快捷短语：`%APPDATA%\Luming\custom_phrases.tsv`（每行 `编码<TAB>短语`，如 `dz<TAB>收货地址`）
- 置顶 / 屏蔽词：`%APPDATA%\Luming\pinned.tsv`、`blocked.tsv`
- 也可直接右键任务栏托盘 `中`/`英` 图标打开「鹿鸣小窗」、切换方案与皮肤或打开配置目录。
