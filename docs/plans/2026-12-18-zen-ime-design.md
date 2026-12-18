# ZenIME（轻音输入法）架构设计文档

> 目标：面向 Windows 10/11 64 位主力机的极简、零冗余、100% 纯本地离线中文拼音输入法。

## 1. 需求边界与核心原则

- **运行模式**：100% 纯本地离线，零联网、零遥测、零广告、零桌面悬浮状态栏（仅系统托盘显示中/英状态）。
- **输入方案**：默认全拼（支持简拼与整句解码），架构层预留双拼切换（内置小鹤双拼、自然码双拼映射表，可通过托盘或配置文件一键切换）。
- **核心习惯**：
  - `Shift` 单击切换中英文（组合键如 `Shift+A` 不误触发）。
  - 极简横排 Direct2D 候选栏，跟随光标、不抢焦点、自动适配 Windows 深色/浅色主题与高 DPI 缩放。
  - 英文/数字直出便利：`Enter` 直接上屏原始英文字母；数字后跟 `.` 自动输出半角小数点。
  - 纯本地动态词频与自造词记忆（`%APPDATA%\ZenIme\user_dict.tsv`），越用越顺手。
- **目标平台**：Windows 10/11 x64（兼容 Win32 桌面软件及 UWP AppContainer 沙箱应用）。

## 2. 总体架构与模块划分

采用 **纯 Rust 双进程 TSF 架构**，将操作系统进程内 DLL 与核心拼音引擎/UI 彻底隔离：

```
[宿主进程: Chrome / VS Code / 微信 / Office / UWP]
        │  加载 COM Text Service
        ▼
┌───────────────────────────────────────────┐
│ ime_tsf.dll (超薄 TSF 外壳)                │
│ - ITfTextInputProcessorEx / KeyEventSink  │
│ - 预编辑串 (Composition) 与上屏            │
│ - Shift 单击判定 / 光标屏幕坐标采集        │
│ - 故障降级：服务断开时自动透传按键不卡死    │
└───────────────────┬───────────────────────┘
                    │ Named Pipe (\\.\pipe\ZenImePipe)
                    │ 二进制帧协议 + AppContainer ACL
                    ▼
┌───────────────────────────────────────────┐
│ ime_server.exe (单实例后台常驻服务)         │
│ - ime-engine (方案映射 / 切分 / Viterbi)   │
│ - base.dict 只读词典 + user_dict 本地学习  │
│ - Direct2D / DirectWrite 极简横排候选窗    │
│ - 系统托盘 (中/英状态 + 方案切换 + 重载)   │
└───────────────────────────────────────────┘
```

### Cargo Workspace 结构

| 模块 | 类型 | 职责 |
| :--- | :--- | :--- |
| `crates/ime-protocol` | lib | 前后端共享轻量二进制 IPC 协议（无外部序列化重依赖） |
| `crates/ime-engine` | lib | 零 Windows 依赖的纯 Rust 拼音引擎，支持全量单元测试 |
| `crates/ime-server` | bin (`ime_server.exe`) | 命名管道服务、Direct2D 候选窗、托盘图标、TOML 配置管理 |
| `crates/ime-tsf` | cdylib (`ime_tsf.dll`) | Windows TSF COM DLL 外壳与注册表/语言配置注册 |
| `tools/dict-builder` | bin | 将开源词表（`rime-ice` 等）编译为紧凑只读 `base.dict` |
| `scripts/` | ps1 | 安装注册 (`install.ps1`)、卸载 (`uninstall.ps1`)、开发热重载 (`dev-reload.ps1`) |

## 3. 核心引擎与交互数据流

1. **按键捕获**：`ime_tsf.dll` 在 `OnTestKeyDown` / `OnKeyDown` 捕获有效按键，封装为 `Request::KeyEvent` 通过 Named Pipe 发给 `ime_server.exe`。
2. **输入方案展开**：
   - 全拼模式：将原始字母串通过合法汉语音节表（~410 音节 + 声母简拼 + `'` 分隔符）构建有向无环图（DAG）。
   - 双拼模式：先按双拼键位表（小鹤 / 自然码）将两键音节映射回标准全拼序列，再进入同一套词典与解码管线。
3. **词典与整句解码**：
   - `base.dict` 采用紧凑二进制格式（Magic + 排序拼音键前缀表 + 词条与对数词频），启动一次性载入紧凑内存结构。
   - 解码器结合 **完整短语精确匹配**、**Viterbi 整句动态规划**（词频 + 词长连贯奖励 + 本地 `user_dict` 权重）、**前缀分步候选**（支持长句分段选词）与 **简拼匹配**，生成排序去重后的候选列表。
4. **响应与渲染**：
   - `ime_server.exe` 返回 `Response`（`handled`、`preedit`、`commit_text`、`is_chinese`），同时异步刷新 Direct2D 横排候选窗位置与内容。
   - `ime_tsf.dll` 根据响应更新 TSF Composition 下划线文本或调用 `Commit` 上屏。

## 4. 容错、稳定性与测试策略

- **宿主零崩溃保障**：`ime_tsf.dll` 内所有 COM 入口包裹 `catch_unwind`，杜绝 Rust panic 跨 FFI 边界；管道连接设置短超时（~50ms），服务异常或重启时立即透传原始按键，不阻塞宿主进程。
- **零外部运行时依赖**：构建产出 `ime_tsf.dll` 仅链接 Windows 原生系统 DLL（`kernel32`/`user32`/`ole32`/`advapi32` 等），不携带第三方运行时 DLL。
- **热更新与测试**：
  - 单元测试覆盖：全拼/双拼切分、简拼、Viterbi 整句、退格/分段选词、标点状态机、IPC 协议编解码、词典构建与加载。
  - 集成测试：无 TSF 注册即可通过本地 Pipe 模拟客户端端到端测试 `ime_server.exe`。
  - 实机测试：通过 `install.ps1` 注册后在记事本、VS Code、浏览器、终端中验证打字、光标跟随、Shift 切换与卸载清理。
