# 鹿鸣 Luming — 项目开发交接文档

> 最后更新：2026-12-28  
> 当前版本：**`v1.3.1`**（已推送 GitHub 并发布 Release，工作区干净）

---

## 1. 项目概览与仓库信息

- **应用名称**：**鹿鸣 Luming**（取自《诗经·小雅·鹿鸣》：“呦呦鹿鸣，食野之苹。”）
- **定位**：面向 Windows 10/11 的**极简、零冗余、默认 100% 纯本地离线**开源中文拼音输入法，纯 Rust 双进程 TSF 架构。
- **GitHub 仓库**：`https://github.com/stohox/Luming`（默认分支 `main`，最新提交 `da765af`）
- **GitHub Releases / 标签**：
  - `v1.0.0` (`e17459d`)：首次发布，图标、多皮肤、离线小窗、英文联想、Shift 修复
  - `v1.1.0` (`38d12c8`)：单文件图形化安装器 + 托盘手动检查更新
  - `v1.2.0` (`dd4838b`)：N-best 整句候选、词频可控、输入小工具、成语补充词库
  - `v1.2.1` (`89bd20b`)：更新检查器在 GitHub API 限流时回退 `releases.atom`
  - `v1.2.2` (`da765af`)：带调拼音输入 + 32 位 TSF 外壳（支持 WPS 等 32 位应用）
  - `v1.3.0`：本地上下文联想、近期优先词频、模糊拼音容错、符号/Emoji 快捷输入，以及 `vscode` 首字母被吞的修复
  - `v1.3.1`（Latest）：修复自造词学习反馈闭环（选过一次的词立刻进第一页，多次确认可上位），新增 `--probe` 候选诊断入口
- **本地路径**：`D:\code\orca\zen-ime`（内部文件与标识已全部统一为 `luming`；仅最外层目录名因先前文件夹窗口占用尚未改名，关闭占用窗口后可直接改名为 `D:\code\orca\luming-ime`，内部脚本均采用相对路径不受影响）。

---

## 2. 目录结构与模块职责

```text
D:\code\orca\zen-ime\
├── assets/
│   ├── luming-icon.svg            # 默认应用图标矢量源文件（潮酷街机 · 敲敲 兔耳终端标）
│   └── luming.ico                 # 5 档多尺寸透明图标（16/24/32/48/256）
├── data/
│   ├── base.dict                  # 编译后只读二进制词典（~41.6 万词条，~20 MB）
│   └── raw/                       # 版本化源词表：base.dict.yaml / 8105.dict.yaml / idioms.dict.yaml（2.1 万条成语）
├── crates/
│   ├── ime-protocol/              # 零依赖二进制 Named Pipe IPC 协议 (\\.\pipe\LumingImePipe)
│   ├── ime-engine/                # 纯 Rust 零 OS 依赖输入引擎
│   │   ├── src/syllable.rs        # 音节切分 DAG、声母简拼与模糊音等价变体
│   │   ├── src/scheme.rs          # 全拼 / 小鹤双拼 / 自然码双拼映射
│   │   ├── src/dict.rs            # 只读二进制词典加载
│   │   ├── src/decoder.rs         # Viterbi 整句解码 + N-best 次优路径 + 前缀分步候选
│   │   ├── src/en_dict.rs         # 纯本地离线高频英文 + 编程词库（大小写保留）
│   │   ├── src/user_dict.rs       # 纯本地词频学习与自造词 (%APPDATA%\Luming\user_dict.tsv)，支持删词/置顶/撤销
│   │   ├── src/pinyin_tone.rs     # 数字标调拼音（v + 数字声调，Unicode 预组合字符）
│   │   ├── src/context.rs         # 本地上下文（上文词→下文词）联想模型，零 OS 依赖、零联网
│   │   ├── src/symbol_dict.rs     # 内置符号/emoji 快捷码表（v+短码，类别浏览 + 精确码）
│   │   ├── src/calc.rs            # v + 算式即时计算
│   │   ├── src/phrases.rs         # 自定义快捷短语
│   │   └── src/session.rs         # 按键状态机（中英双模式预测、标点、退格撤销、小工具分发）
│   ├── ime-tsf/                   # 64 位 Windows TSF COM DLL -> dist/luming_tsf.dll (335 KB)
│   │   ├── build.rs               # 纯 Rust 零外部工具 COFF .rsrc 嵌入 luming.ico
│   │   ├── src/guid.rs            # CLSID_LUMING_IME / GUID_PROFILE_LUMING_IME / DISPLAY_NAME="鹿鸣 Luming"
│   │   ├── src/register.rs        # COM + TSF Profile 双位数注册（覆盖前自动注销旧 Profile 刷新名称与图标）
│   │   ├── src/text_service.rs    # ITfTextInputProcessorEx / KeyEventSink（含 Shift 与 Ctrl+Space）
│   │   └── src/pipe_client.rs     # 容错 Named Pipe 客户端 + 自动拉起 Luming.exe --background
│   └── ime-server/                # 后台引擎 + UI 服务 -> dist/Luming.exe (872 KB)
│       ├── build.rs               # 纯 Rust COFF .rsrc 嵌入 luming.ico
│       ├── src/config.rs          # %APPDATA%\Luming\config.toml（scheme/page_size/theme/skin/font_name/font_size）
│       ├── src/skin.rs            # 4 套皮肤 × 浅/深色色板 + 非矩形窗口裁剪 (SetWindowRgn + D2D PathGeometry)
│       ├── src/host.rs            # 会话托管、焦点追踪、180ms Shift 防抖切换
│       ├── src/ui.rs              # Direct2D 候选窗 + SDF 抗锯齿透明托盘图标 + 非阻塞 WH_KEYBOARD_LL Shift 监听
│       ├── src/chat_window.rs     # 纯本地离线「鹿鸣小窗」（试打测词 + 常用语一键复制，phrases.txt）
│       ├── src/localtime.rs       # 本地日期/时间/星期快捷输入
│       ├── src/updater.rs         # 用户主动触发的 WinHTTP 手动检查更新（API 限流时回退 releases.atom）
│       └── tests/e2e_pipe.rs      # 实机 dist/ 端到端 IPC + COM DLL 测试（隔离 APPDATA）
├── tools/
│   ├── dict-builder/              # data/raw/*.yaml -> data/base.dict 编译器
│   ├── replay-bench/              # 离线回放评测（首选命中率 / 错拼容错 / 上下文联想 / 延迟）
│   └── luming-setup/              # 纯 Rust 单文件图形化安装/升级/卸载器 -> dist/Luming-Setup-v1.3.1-x64.exe (9.6 MB)
│       ├── build.rs               # miniz_oxide 压缩内嵌核心文件 + COFF 嵌入 icon + UAC Manifest
│       ├── src/installer.rs       # 停服 / 清理旧 ZenIme / 占用 DLL 改名让路 + 重启清理 / 双位数 COM 注册 / 系统卸载项 / 降权拉起 Luming.exe
│       └── src/main.rs            # Direct2D 圆角自绘安装/升级/卸载界面（支持 --uninstall / --silent / --purge）
├── scripts/
│   ├── build-dist.ps1             # 一键构建 Luming.exe + luming_tsf.dll [+ luming_tsf32.dll] + Luming-Setup-v<ver>-x64.exe
│   ├── verify-pe.ps1              # 校验 PE32+ x64、零非系统 DLL 依赖、COM 导出
│   ├── package-release.ps1        # 打包便携版 Luming-v<ver>-win64.zip
│   ├── install.ps1 / uninstall.ps1 / dev-reload.ps1
└── docs/
    ├── HANDOVER.md                # 本交接文档（已随 47f10e0 提交到仓库）
    └── plans/
        ├── 2026-12-18-luming-ime-design.md
        ├── 2026-12-18-luming-ime-visual-and-chat-design.md
        └── 2026-12-19-luming-v1.2-requirement-plan.md   # v1.2 证据基线 + 竞品考古 + 需求排序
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
3. **v1.2 输入能力**：
   - **N-best 整句候选**：Viterbi 次优路径一并给出 2~3 条完整整句。
   - **候选词可控**：`Ctrl+数字` 删词、`Ctrl+0` 置顶、`Ctrl+Backspace` 撤销删除，纯本地 TSV 存储；**只有显式选中非首位候选才计入词频学习**。
   - **输入小工具**：`v` + 算式算结果、`v` + 数字标调拼音（如 `vbei3jing1` → `běijīng`，`v` 代 `ü`，`5`/`0` 轻声）、`rq`/`sj`/`xq` 本地日期/时间/星期、网址邮箱直通、自定义快捷短语、`[`/`]` 以词定字。
   - **32 位 TSF 外壳 `luming_tsf32.dll`**：让 WPS 等 32 位应用也能正常出候选窗；安装器用 `System32` 与 `SysWOW64` 的 `regsvr32` 分别注册/注销两种位数。
4. **启动与安装约定**：
   - 直接双击 `Luming.exe` 会启动服务并**立即弹出「鹿鸣小窗」**（后台已有实例则唤醒）；开机自启、安装器与 `luming_tsf*.dll` 拉起时传 `--background` 静默驻留托盘。
   - `Luming-Setup.exe` 为 release 自动嵌入 `requireAdministrator` + `PerMonitorV2` 清单（debug/test 嵌入 `asInvoker` 以便 `cargo test` 免提权运行）。
   - 升级时保留 `%APPDATA%\Luming\` 全部用户数据；若 `luming_tsf.dll`/`luming_tsf32.dll` 被占用则原位重命名让路并调用 `MoveFileExW(MOVEFILE_DELAY_UNTIL_REBOOT)` 清理。
5. **「候选更懂你 + 打字更省力」优化（2026-12-28 新增，尚未发版）**：
   - **本地上下文联想**：`ContextModel`（`context.rs`）从上屏中文片段学习 `上文词 → 下文词` 接续计数；`EngineHost` 持有模型，每次按键通过 `handle_key_with_context` 传给 `decode_with_context`，`push_cand` 加 `context.boost()`（上限 14，只在同一分数带内重排，不跨带、不覆盖 pin）。`host.rs` 负责加载 / 节流保存 `%APPDATA%\Luming\context.tsv`（`MoveFileExW` 原子替换），`Request::Shutdown` 时补存。零联网、零遥测。
   - **近期优先词频**：`user_dict.rs` 新增 `effective_count()` / `recency_factor()`（30 天半衰期），decoder 的 `user_boost` 与 Viterbi edge score 全部改用衰减后的量级；旧词自然回落到词典排序，新近选过的词保持强信号。
   - **模糊拼音容错**：`syllable.rs` 的 `fuzzy_syllable_variants()` 生成平翘舌 / 前后鼻音 / n-l 及组合变体，`decoder.rs` 的 `fuzzy_key_variants()` 做有界笛卡尔积（≤16），模糊候选分数带（62 + ln(weight)）严格低于精确带（80 + ln(weight)），且 `pinyin_key` 记录真实拼音，不污染学习。
   - **可对照评测**：`DecodeConfig { fuzzy }` + `decode_with_config()` 供 `tools/replay-bench` 做 A/B；`Session::handle_key` / `decoder::decode` 保留旧签名包装默认行为，兼容性不受影响。
   - **顺带修复 v1.2.2 遗留问题**：`pinyin_tone::is_tone_input` 增加「剥离声调数字后须能切分为合法音节」约束，`vscode` / `vue` 等 `v` 开头的英文不再被带调拼音模式吞掉首字母（由 `e2e_pipe` 回归用例覆盖）。
   - **自造词反馈闭环修复（2026-12-29）**：原 `1a` 把用户词典自造词放在 40 分带，选过一次的词仍排到 38 名之后，用户无法再选它来强化学习。现改为 `84 + ln(eff+1)*5 + 音节*4`，并以**同一拼音 key 的词典最高分 + 6** 为上限：选 1 次进第一页、多次确认可压过同 key 词典词，但碎片串（如 `ni ha o` 的 你哈哦）仍不能跨 key 抢 你好 的位置。用 `tools/replay-bench --probe "<code>" --user-dict <path>` 可复现真实候选排序。
6. **符号 / Emoji 输入（2026-12-28 新增）**：
   - `symbol_dict.rs` 内置静态码表（9 个类别浏览码 + ~25 个精确码），`PhraseBook::lookup` 把它作为**最低优先级层**追加（用户 `custom_phrases.tsv` > dynamic > builtin），因此用户可用同名编码覆盖或扩展；符号候选无 `pinyin_key`，绝不污染词频学习。
   - 全部编码为 `v` + 非拼音短码，单测 `codes_never_collide_with_calculator_or_tone_pinyin` 保证不与计算器 / 带调拼音 / 正常拼音冲突。
   - `ui.rs` 的 `DrawText` 改用 `D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT`，配合 DirectWrite 字体回退让彩色 emoji 正常显示。
7. **纯本地离线红线**：
   - 除用户主动右键点击托盘「检查更新…」外，全程序零后台网络请求、零遥测；`verify-pe.ps1` 确认仅 `Luming.exe` 导入 `winhttp.dll`，TSF DLL 与安装器无网络库导入。新增的上下文模型只读写本地 TSV，不涉及网络。

---

## 4. 构建、测试与发版命令（重要环境备注）

> **工具链注意**：本机默认 PATH 中有 MSVC Rust，而本项目 `rust-toolchain.toml` 固定使用 **`stable-x86_64-pc-windows-gnu`**（位于 `$env:USERPROFILE\.cargo\bin`，零 MSVC/rc.exe 依赖）。执行 `cargo` 前需前置 PATH，且**必须先 `cd` 进项目目录**让 rustup 读到 `rust-toolchain.toml`（用 `--manifest-path` 从别的 cwd 运行会回落到 MSVC 而失败）：
> ```powershell
> cd D:\code\orca\zen-ime
> $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
> ```
> 本机代理（推送 GitHub / `gh` 时使用）：`http://127.0.0.1:7890`。
> 32 位 TSF 外壳为可选构建依赖：`rustup target add i686-pc-windows-gnu`，设置 `LUMING_MINGW32_DIR`（含 `bin\i686-w64-mingw32-gcc.exe`）或直接指定 `CARGO_TARGET_I686_PC_WINDOWS_GNU_LINKER`；缺失时 `build-dist.ps1` 会复用已有的 `dist\luming_tsf32.dll`。

```powershell
# 1. 全量单元测试（当前 49/49 通过，1 个 e2e ignored）
cargo test --workspace

# 2. 构建 dist/（含 Luming.exe、luming_tsf.dll、luming_tsf32.dll、Luming-Setup-v<ver>-x64.exe）
powershell -ExecutionPolicy Bypass -File scripts\build-dist.ps1

# 3. PE 依赖与导出校验
powershell -ExecutionPolicy Bypass -File scripts\verify-pe.ps1

# 4. 端到端 IPC + COM DLL 实机测试（测试前需临时停掉后台运行的 Luming.exe）
cargo test -p ime-server --test e2e_pipe -- --ignored --nocapture

# 5. 打包绿色便携版 ZIP
powershell -ExecutionPolicy Bypass -File scripts\package-release.ps1 -Version "1.3.1"

# 6. 离线回放评测（release 更贴近真实延迟）
cargo run --release -p replay-bench -- --context

# 7. 诊断单个输入的真实候选排序（可加载用户词典复现现场）
cargo run --release -p replay-bench -- --probe "hun'yuan" --user-dict "$env:APPDATA\Luming\user_dict.tsv"
```

> **评测基线（2026-12-28，3000 条抽样，release）**：正常拼音 top1 63.43% / top5 76.07%，p50 0.947ms / p95 2.325ms；注入错拼 top5 48.07%（关闭模糊仅 1.74%，**+46.33pp**）；模拟偏好学习后非首选词 top1 0% → 98.50%；上下文回放无回归（+0.00pp）。

---

## 5. 后续可选迭代方向（供新对话参考）

- **v1.2 规划中已提出但尚未落地的候选**（详见 `docs/plans/2026-12-19-luming-v1.2-requirement-plan.md`）：
  - 配置错误显式告警 + 保留上次可用配置；合成期间候选窗锚点锁定（防终端/滚动漂移）；`PreserveKey` 支持 Alt 组合键。
  - 托盘增加词库管理 / 设置面板 / 横竖排切换 / 关闭动态调频开关。
  - 将本地根目录 `D:\code\orca\zen-ime` 改名为 `D:\code\orca\luming-ime`（关闭占用该目录的窗口后执行）。
  - 接入 GitHub Actions（打 Tag 自动构建并发布 `Luming-Setup-v*-x64.exe`）与微软 `winget-pkgs` 官方包源。
  - 若面向大规模公众分发，可考虑代码签名证书以消除 Windows SmartScreen 未知发布者提示。
