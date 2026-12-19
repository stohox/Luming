# 鹿鸣 Luming — 项目开发交接文档

> 最后更新：2026-12-18  
> 当前版本：**`v1.1.0`**（工作区干净，已推送至 GitHub 并发布 Release）

---

## 1. 项目概览与仓库信息

- **应用名称**：**鹿鸣 Luming**（取自《诗经·小雅·鹿鸣》：“呦呦鹿鸣，食野之苹。”）
- **定位**：面向 Windows 10/11 64 位的**极简、零冗余、默认 100% 纯本地离线**开源中文拼音输入法，纯 Rust 双进程 TSF 架构。
- **GitHub 仓库**：`https://github.com/stohox/Luming`（默认分支 `main`，最新提交 `38d12c8`）
- **GitHub Releases**：
  - `v1.0.0`：`https://github.com/stohox/Luming/releases/tag/v1.0.0`
  - `v1.1.0`（Latest）：`https://github.com/stohox/Luming/releases/tag/v1.1.0`
    - `Luming-Setup-v1.1.0-x64.exe`（8.76 MB，单文件图形化安装/覆盖升级/卸载程序）
    - `Luming-v1.1.0-win64.zip`（8.30 MB，绿色便携包）
- **本地路径**：`D:\code\orca\zen-ime`（注：项目内部文件与标识已全部统一为 `luming`；仅最外层目录名因先前文件夹窗口占用尚未改名，关闭占用窗口后可直接改名为 `D:\code\orca\luming-ime`，内部脚本均采用相对路径不受影响）。

---

## 2. 目录结构与模块职责

```text
D:\code\orca\zen-ime\
├── assets/
│   ├── luming-icon.svg            # 默认应用图标矢量源文件（潮酷街机 · 敲敲 兔耳终端标）
│   └── luming.ico                 # 5 档多尺寸透明图标（16/24/32/48/256）
├── crates/
│   ├── ime-protocol/              # 零依赖二进制 Named Pipe IPC 协议 (\\.\pipe\LumingImePipe)
│   ├── ime-engine/                # 纯 Rust 零 OS 依赖输入引擎
│   │   ├── src/syllable.rs        # 音节切分 DAG 与声母简拼
│   │   ├── src/scheme.rs          # 全拼 / 小鹤双拼 / 自然码双拼映射
│   │   ├── src/dict.rs            # 只读二进制词典加载 (base.dict, ~39.4 万词条)
│   │   ├── src/decoder.rs         # Viterbi 整句解码 + 前缀分步候选
│   │   ├── src/en_dict.rs         # 纯本地离线高频英文 + 编程词库（大小写保留）
│   │   ├── src/user_dict.rs       # 纯本地词频学习与自造词 (%APPDATA%\Luming\user_dict.tsv)
│   │   └── src/session.rs         # 按键状态机（中英双模式预测、标点、退格撤销）
│   ├── ime-tsf/                   # 64 位 Windows TSF COM DLL -> dist/luming_tsf.dll (0.33 MB)
│   │   ├── build.rs               # 纯 Rust 零外部工具 COFF .rsrc 嵌入 luming.ico
│   │   ├── src/guid.rs            # CLSID_LUMING_IME / GUID_PROFILE_LUMING_IME / DISPLAY_NAME="鹿鸣 Luming"
│   │   ├── src/register.rs        # COM + TSF Profile 注册（覆盖前自动注销旧 Profile 刷新名称与图标）
│   │   ├── src/text_service.rs    # ITfTextInputProcessorEx / KeyEventSink（含 Shift 与 Ctrl+Space）
│   │   └── src/pipe_client.rs     # 容错 Named Pipe 客户端 + 自动拉起 Luming.exe --background
│   └── ime-server/                # 后台引擎 + UI 服务 -> dist/Luming.exe (0.79 MB)
│       ├── build.rs               # 纯 Rust COFF .rsrc 嵌入 luming.ico
│       ├── src/config.rs          # %APPDATA%\Luming\config.toml（含 SkinId / ThemeMode / InputScheme）
│       ├── src/skin.rs            # 4 套皮肤 × 浅/深色色板 + 非矩形窗口裁剪 (SetWindowRgn + D2D PathGeometry)
│       ├── src/host.rs            # 会话托管、焦点追踪、180ms Shift 防抖切换
│       ├── src/ui.rs              # Direct2D 候选窗 + SDF 抗锯齿透明托盘图标 + 非阻塞 WH_KEYBOARD_LL Shift 监听
│       ├── src/chat_window.rs     # 纯本地离线「鹿鸣小窗」（试打测词 + 常用语一键复制，phrases.txt）
│       ├── src/updater.rs         # 用户主动触发的 WinHTTP 手动检查更新（默认零后台联网）
│       └── tests/e2e_pipe.rs      # 实机 dist/ 端到端 IPC + COM DLL 测试（隔离 APPDATA）
├── tools/
│   ├── dict-builder/              # rime-ice 词表 -> data/base.dict 编译器
│   └── luming-setup/              # 纯 Rust 单文件图形化安装/升级/卸载器 -> dist/Luming-Setup-v1.1.0-x64.exe (8.76 MB)
│       ├── build.rs               # miniz_oxide 压缩内嵌 3 个核心文件 + COFF 嵌入 icon + UAC Manifest
│       ├── src/installer.rs       # 停服 / 清理旧 ZenIme / 占用 DLL 改名让路 + 重启清理 / 注册系统卸载项 / 降权拉起 Luming.exe
│       └── src/main.rs            # Direct2D 圆角自绘安装/升级/卸载界面（支持 --uninstall / --silent / --purge）
├── scripts/
│   ├── build-dist.ps1             # 一键构建 Luming.exe + luming_tsf.dll + Luming-Setup-v<ver>-x64.exe
│   ├── verify-pe.ps1              # 校验 PE32+ x64、零非系统 DLL 依赖、4 个 COM 导出
│   ├── package-release.ps1        # 打包便携版 Luming-v<ver>-win64.zip
│   ├── install.ps1 / uninstall.ps1 / dev-reload.ps1
└── docs/plans/
    ├── 2026-12-18-luming-ime-design.md
    └── 2026-12-18-luming-ime-visual-and-chat-design.md
```

---

## 3. 核心已实现能力与重要设计约定

1. **皮肤系统（`SkinId` × `ThemeMode`，候选窗 + 离线小窗 + 托盘图标三处联动）**：
   - **`default`（默认，无皮肤）**：极简原生精修风格。
   - **`star_rail`**：星轨短信 · 轻奢幻想（象牙暖白/星夜蓝 + 香槟金 + 不对称切角 + `✦`）。
   - **`knock_knock`**：潮酷街机 · 敲敲（2px 粗描边 + 荧光青柠 `#D2F801` 胶囊高亮 + 活力橙光标）。
   - **`cyber_hud`**：全息切角终端 · 边缘行者（右上 45° 切角 + 左侧强调条 + 电青/洋红）。
2. **中英文切换 & 英文单词联想**：
   - 双保险 Shift 单击切换：TSF `OnTestKeyUp`/`OnKeyUp` + 仅在鹿鸣聚焦时生效的无阻塞 `WH_KEYBOARD_LL` + `180ms` 防抖 + `Ctrl+Space` 备用。
   - 英文模式输入字母实时弹出离线联想词（保留大小写）；第 1 项保持原文防误改（`Space` 提交 `原文 + 空格`，`Enter` 提交原文），`2`~`5` 或 `Tab+Space` 补全候选词。
3. **启动与安装约定**：
   - 直接双击 `Luming.exe` 会启动服务并**立即弹出「鹿鸣小窗」**（若后台已在运行则唤醒已有实例弹出小窗）；开机自启、`Luming-Setup.exe` 与 `luming_tsf.dll` 拉起时传 `--background` 静默驻留托盘。
   - `Luming-Setup.exe` 为 release 自动嵌入 `requireAdministrator` + `PerMonitorV2` 清单（debug/test 嵌入 `asInvoker` 以便 `cargo test` 免提权运行）。
   - 升级时保留 `%APPDATA%\Luming\` 全部用户数据；若 `luming_tsf.dll` 被占用则原位重命名并调用 `MoveFileExW(MOVEFILE_DELAY_UNTIL_REBOOT)` 清理。
4. **纯本地离线红线**：
   - 除用户主动右键点击托盘「检查更新…」外，全程序零后台网络请求、零遥测。

---

## 4. 构建、测试与发版命令（重要环境备注）

> **工具链注意**：本机默认 PATH 中有 MSVC Rust，而本项目 `rust-toolchain.toml` 固定使用 **`stable-x86_64-pc-windows-gnu`**（位于 `$env:USERPROFILE\.cargo\bin`，零 MSVC/rc.exe 依赖）。执行 `cargo` 前需前置 PATH：
> ```powershell
> $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
> ```
> 本机代理（推送 GitHub / `gh` 时使用）：`http://127.0.0.1:7890`。

```powershell
# 1. 全量单元测试（当前 26/26 通过）
cargo test --workspace

# 2. 构建 dist/（含 Luming.exe、luming_tsf.dll、Luming-Setup-v<ver>-x64.exe）
powershell -ExecutionPolicy Bypass -File scripts\build-dist.ps1

# 3. PE 依赖与导出校验
powershell -ExecutionPolicy Bypass -File scripts\verify-pe.ps1

# 4. 端到端 IPC + COM DLL 实机测试（测试前需临时停掉后台运行的 Luming.exe）
cargo test -p ime-server --test e2e_pipe -- --ignored --nocapture

# 5. 打包绿色便携版 ZIP
powershell -ExecutionPolicy Bypass -File scripts\package-release.ps1 -Version "1.1.0"
```

---

## 5. 后续可选迭代方向（供新对话参考）

- **用户已提及/可优先做的优化**：
  - 将本地根目录 `D:\code\orca\zen-ime` 改名为 `D:\code\orca\luming-ime`（关闭占用该目录的窗口后执行）。
  - 如有需要可继续扩充 `en_dict.rs` 英文词库、新增更多皮肤、或增加「候选窗竖排/横排切换」「皮肤预览设置面板」。
  - 接入 GitHub Actions（打 Tag 自动构建并发布 `Luming-Setup-v*-x64.exe`）与微软 `winget-pkgs` 官方包源。
  - 若面向大规模公众分发，可考虑代码签名证书以消除 Windows SmartScreen 未知发布者提示。
