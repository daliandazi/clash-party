# Rust 后端迁移计划（去除 Node.js 依赖）

**目标：** 把 `src/node-backend`（打包后的 64MB Node sidecar）承担的全部业务逻辑迁到 Tauri 的 Rust 进程里，最终安装包和运行时都不再包含 Node.js。

**架构：** 迁移期间 Rust 和 Node 并存。前端统一走 `bridge.invoke(channel)`：channel 已在 Rust 注册的，走 Tauri `invoke`；其余继续走 Node HTTP。按模块逐批切换，每批独立可发布。全部切完后删除 Node sidecar 和 shim。

**技术栈：** Tauri 2.12、tokio、serde / serde_yaml_ng、reqwest、tokio-tungstenite、rquickjs（JS 覆写脚本）、现有 Tauri 插件（dialog、opener 等）。

---

## 不变的约束

- 数据目录沿用 Tauri `app_data_dir()`。它和现在传给 Node 的 `NODE_BACKEND_DATA_DIR` 是同一个目录，文件名和 YAML 格式保持不变，用户数据无需迁移。
- 前端 channel 名称和参数顺序保持不变。参数映射集中在 `src/renderer/src/utils/rust-routes.ts`。
- 每一批完成后都要通过：`cargo clippy`、`cargo test`、`pnpm run format:check && pnpm run lint:check && pnpm run typecheck`、`pnpm exec vitest run`、`pnpm run build:fe`。

## 迁移顺序：先外围，配置和内核最后

Node 在内存里缓存了 `config.yaml`、`mihomo.yaml`、`profile.yaml`、`override.yaml`，`src/main` 下有 34 个文件在进程内直接调用 `getAppConfig`、`patchControledMihomoConfig`、`restartCore`。

所以配置写入和内核管理放到最后一起迁。在此之前，Rust 需要改配置或调用内核时，通过 `node_client` 调 Node 现有的 `POST /api/invoke/:channel`。Node 的广播事件由 Rust 订阅 `/ws/events` 获得。只读的 YAML 字段可以由 Rust 直接读文件，因为 Node 改配置时总是同步写盘。

前端事件同时监听 Node WS 和 Tauri 事件。Rust 用 `emit` 发出与 Node 同名的事件（`appConfigUpdated` 等）。最后一阶段删掉 Node WS 即可。

## 阶段划分

| 阶段 | 内容                                                                                       | 状态 |
| ---- | ------------------------------------------------------------------------------------------ | ---- |
| 0    | 删除 Sub-Store                                                                             | ✅   |
| 1    | 路由层，以及窗口和系统类命令                                                               | ✅   |
| 2    | 无副作用的文件读写                                                                         | ✅   |
| 3    | Node 通信基础设施、托盘、悬浮窗、全局快捷键、复制环境变量、Dock 图标                       |      |
| 4    | 系统代理、PAC、SSID、开机启动、DNS、TUN 权限                                               |      |
| 5    | 定时任务：订阅更新、自动切换、运行健康、备份（WebDAV/本地/Gist）、插件、更新检查、主题下载 |      |
| 6    | 配置读写、profile 生成（factory，JS 覆写用 rquickjs）、内核进程管理、mihomoApi 与事件流    |      |
| 7    | 删除 `src/node-backend`、shim、`build:node`/bun，以及 sidecar 配置                         |      |

每个阶段开始前，先把对应 TS 模块的测试改写成 Rust 测试作为行为基准。

---

## 阶段 1：路由层和窗口/系统命令

这些 channel 在 Node 里目前要么是 noop，要么已经坏了：

- `getFilePath` 在 shim 里永远返回 `undefined`，导致"导入本地文件"不可用。
- `quitApp` 只退出 Node 进程，Tauri 窗口还开着。
- `openFile` 是空操作。

把它们迁到 Rust 后，这些 bug 会同时修复。

| channel             | 参数                         | Rust 命令                                                                  |
| ------------------- | ---------------------------- | -------------------------------------------------------------------------- |
| `getVersion`        | —                            | `get_version`                                                              |
| `platform`          | —                            | `get_platform`（返回 Node 风格：`darwin`/`win32`/`linux`）                 |
| `readTextFile`      | `filePath`                   | `read_text_file`                                                           |
| `getFilePath`       | `ext[], title?, filterName?` | `pick_files`                                                               |
| `openFile`          | `type, id, ext?`             | `open_data_file`                                                           |
| `showMainWindow`    | —                            | `show_main_window`                                                         |
| `closeMainWindow`   | —                            | `hide_main_window`（和 Electron 一致：关闭即隐藏）                         |
| `triggerMainWindow` | `force?`                     | `trigger_main_window`（读取 `config.yaml` 的 `triggerMainWindowBehavior`） |
| `setAlwaysOnTop`    | `alwaysOnTop`                | `set_always_on_top`                                                        |
| `isAlwaysOnTop`     | —                            | `is_always_on_top`                                                         |
| `openDevTools`      | —                            | `open_devtools`                                                            |
| `relaunchApp`       | —                            | `relaunch_app`                                                             |
| `quitApp`           | —                            | `quit_app`                                                                 |

### 任务 1：系统信息命令（`get_version`、`get_platform`、`read_text_file`）

- 新建 `src-tauri/src/system.rs`，`get_platform` 的映射写成纯函数并加单元测试。

### 任务 2：路径模块和 `open_data_file`

- 新建 `src-tauri/src/paths.rs`：`data_dir`、`profile_path(id)`、`override_path(id, ext)`、`app_config_path`。
- 校验 `id`：拒绝空值、`/`、`\`、`..`；`ext` 只允许 `yaml`/`js`。
- 用 opener 插件的 `open_path` 打开文件。为路径构造和校验写单元测试。

### 任务 3：窗口命令和生命周期

- 重写 `src-tauri/src/commands.rs`：`show_main_window`、`hide_main_window`、`trigger_main_window`、`set_always_on_top`、`is_always_on_top`、`open_devtools`、`quit_app`、`relaunch_app`。
- `trigger_main_window` 的判断写成纯函数 `should_toggle(force, behavior)`，加单元测试。配置读取用 `serde_yaml_ng`，只取 `triggerMainWindowBehavior` 一个字段，默认值为 `show`。
- `lib.rs` 处理主窗口的 `CloseRequested`：调用 `prevent_close()` 再隐藏窗口，修复点关闭按钮后主窗口被销毁、托盘也唤不回的问题。
- `sidecar::stop_node_backend` 发出 SIGTERM 后，最多等 3 秒让 Node 退出（Node 退出时会停内核、关系统代理），避免重启后新旧进程同时操作内核。

### 任务 4：文件选择 `pick_files`

- 使用 `tauri-plugin-dialog` 的 `blocking_pick_files`（在 async command 里执行，不阻塞主线程）。

### 任务 5：前端路由层

- 新建 `src/renderer/src/utils/rust-routes.ts`：把 `channel → { command, args(...) }` 的映射写成纯函数 `resolveRustRoute`，不依赖 `window`，方便在 vitest 的 node 环境里测试。
- 新建 `src/renderer/src/utils/rust-routes.test.ts`。
- `bridge.ts` 的 `invoke`：Tauri 模式下先查路由，命中就调用 `__TAURI__.core.invoke`。

### 任务 6：清理 Node 端已迁走的 handler

- 从 `src/node-backend/handlers.ts` 删除上表中的 channel。Electron 的 `src/main/utils/ipc.ts` 不改。

### 任务 7：验证

- 运行"不变的约束"里列出的全部检查，再跑 `cargo build`。
- 手动验证（需要运行 `pnpm tauri:dev`）：
  - 导入本地订阅文件能弹出选择框。
  - 订阅和覆写的"打开文件"能用系统编辑器打开。
  - 置顶按钮能切换。
  - Cmd+Q 能完整退出，内核和系统代理都被清理。
  - 点关闭按钮后，能从托盘重新打开窗口。
  - 设置里的"重启应用"能正常重启。

---

## 阶段 2：无副作用的文件读写

判定标准：Node 端实现只做"读文件"或"原子写文件"，没有内存缓存、热重载或其他副作用。
`config.yaml`、`profile.yaml` 只读不写：Node 改配置时总是同步写盘，所以 Rust 读文件拿到的就是最新值。

| channel                | 参数            | Rust 命令             | 行为（对照 Node 实现）                                                                                                 |
| ---------------------- | --------------- | --------------------- | ---------------------------------------------------------------------------------------------------------------------- |
| `getRuleStr`           | `id`            | `get_rule_str`        | 读 `rules/{id}.yaml`（`src/main/utils/ipc.ts`）                                                                        |
| `setRuleStr`           | `id, str`       | `set_rule_str`        | 原子写 `rules/{id}.yaml`                                                                                               |
| `getOverride`          | `id, ext`       | `get_override`        | 读 `override/{id}.{ext}`，ext ∈ js/yaml/log；文件不存在返回 `""`（`config/override.ts`）                               |
| `setOverride`          | `id, ext, str`  | `set_override`        | 原子写，ext ∈ js/yaml                                                                                                  |
| `getProfileStr`        | `id?`           | `get_profile_str`     | 读 `profiles/{id or 'default'}.yaml`；不存在返回 `"proxies: []\nproxy-groups: []\nrules: []\n"`（`config/profile.ts`） |
| `readTheme`            | `theme`         | `read_theme`          | 读 `themes/{theme}`；不存在返回 `""`（`resolve/theme.ts`）                                                             |
| `writeTheme`           | `theme, css`    | `write_theme`         | 原子写 `themes/{theme}`                                                                                                |
| `readImageFileDataURL` | `filePath`      | `read_image_data_url` | `data:{mime};base64,...`，mime 按扩展名（`sys/misc.ts`）                                                               |
| `getInterfaces`        | —               | `get_interfaces`      | `{ [name]: [{ address, netmask, family: 'IPv4'                                                                         | 'IPv6', internal }] }` |
| `getFileStr`           | `path`          | `get_work_file_str`   | 绝对路径直接读；否则相对工作目录（`config/profile.ts`）                                                                |
| `setFileStr`           | `path, content` | `set_work_file_str`   | 同上，原子写                                                                                                           |

工作目录：`config.yaml` 的 `diffWorkDir` 为 true 时用 `work/{current or 'default'}`，否则用 `work`。`current` 取自 `profile.yaml`。
绝对路径判定和 Node 一致：以 `/` 开头，或匹配 `^[a-zA-Z]:\\`。

### 实现要求

- `src-tauri/src/fsutil.rs`：`atomic_write(path, bytes)`。用 `tempfile::NamedTempFile::new_in(父目录)` 写入，`sync_all` 后 `persist` 覆盖目标；失败时不能破坏原文件。
- `src-tauri/src/paths.rs` 增加 `rule_path`、`theme_path`、`profile_config_path`、`work_dir`。`id` 和 `theme` 都要经过 `validate_id`。
- `src-tauri/src/files.rs`：放上表中的命令。纯逻辑（mime 映射、工作目录解析、默认 profile 字符串）写成独立函数并加单元测试。文件读写用 `tempfile::tempdir()` 测试。
- 新依赖：`base64`、`if-addrs`；`tempfile` 从 dev-dependencies 移到 dependencies。
- `rust-routes.ts` 和 `rust-routes.test.ts` 增加上表的映射。
- `src/node-backend/handlers.ts` 删除上表中的 channel 和由此产生的无用 import。不改 `src/main/`。

---

## 阶段 3：托盘、悬浮窗、快捷键

Electron 版的行为参考 `src/main/resolve/tray.ts`、`floatingWindow.ts`、`shortcut.ts`。在 Node sidecar 里这些都是 noop shim，所以目前 Tauri 版托盘菜单只有两项，快捷键和悬浮窗都不生效。

### 3a：基础设施和托盘

**`src-tauri/src/node_client.rs`**（Rust → Node）

- `invoke(channel: &str, args: serde_json::Value /* 数组 */) -> Result<serde_json::Value, String>`：调用 `POST http://127.0.0.1:{port}/api/invoke/{channel}`，body 为 `{"args": [...]}`。响应 `{"result": x}` 返回 x，`{"invokeError": e}` 返回 Err(e)。端口取 `sidecar::get_port()`，没拿到时等待，最多 10 秒，写法参考 `commands::get_node_backend_port`。
- HTTP 客户端用 `reqwest`，已经是依赖树里的 0.13（关闭默认 features，打开 `json`）。加 15 秒超时。
- `subscribe_events(app)`：连接 `ws://127.0.0.1:{port}/ws/events`（`tokio-tungstenite`），断线 2 秒后重连。收到消息 `{channel, args}` 后，凡是影响托盘的 channel（`appConfigUpdated`、`controledMihomoConfigUpdated`、`profileConfigUpdated`、`groupsUpdated`）都要防抖 300ms 再重建托盘菜单并刷新图标。注意：Node 发出的事件仍由前端自己通过 WS 接收，Rust 不转发。

**`src-tauri/src/events.rs`**（Rust → 前端）

- `notify(app, channel)`：调用 `app.emit(channel, ())`。前端 `bridge.on/removeListener` 在 Tauri 模式下除了 Node WS，还要用 `window.__TAURI__.event.listen(channel, ...)` 监听同名事件。handler 的调用方式与 WS 一致：`handler({}, ...args)`，其中 args 为 payload；payload 为 null 时 args 为空数组。`runtime.d.ts` 补上 `event.listen` 的类型（返回 `Promise<() => void>`），unlisten 函数按 handler 保存，`removeListener` 时调用。
- 同时检查 `tauri.conf.json` 里的 `withGlobalTauri` 是否已开启（应该已开启），以及 capability 是否需要 `core:event:default`（`core:default` 已包含）。

**`src-tauri/src/i18n.rs`**

- 在编译期 `include_str!` 5 个 `src/renderer/src/locales/*.json`，解析为扁平 `HashMap<String,String>`。
- `t(lang, key)`：先查 lang，再查 `en-US`，都没有就返回 key。语言取 `config.yaml` 的 `language`，默认 `zh-CN`。

**`src-tauri/src/app_config.rs`**（只读）

- 用 `#[derive(Deserialize, Default)] #[serde(rename_all="camelCase")]` 结构体读取 `config.yaml` 中托盘、快捷键、悬浮窗用到的字段：`language`、`sysProxy.enable`、`sysProxy.host`、`envType`、`autoCloseConnection`、`proxyInTray`、`showCurrentProxyInTray`、`trayProxyGroupStyle`、`swapTrayClick`、`disableTrayIconColor`、`disableTray`、`useDockIcon`、`showFloatingWindow`、`customTrayIcon`、`customTrayIcons{off,sysProxy,tun}`，以及所有 `*Shortcut` 字段。字段名以 `src/shared/types.d.ts` 的 IAppConfig 为准。
- 同理读取 `mihomo.yaml` 的 `mode`、`tun.enable`、`mixed-port`（默认 7890），以及 `profile.yaml` 的 `current` 和 `items[{id,name}]`。
- 读失败或解析失败时一律使用默认值。所有字段都是 Option，默认值和 `src/main/utils/template.ts` 一致。

**`src-tauri/src/tray.rs`**（重写）

- 菜单结构与 `buildContextMenu` 一致，依次为：
  - 显示窗口、显示/关闭悬浮窗
  - 分隔线，规则/全局/直连（`CheckMenuItem` 模拟单选）
  - 分隔线，系统代理、虚拟网卡（勾选项）
  - 代理组（`proxyInTray` 时显示，Linux 除外；数据来自 `node_client::invoke("mihomoGroups", [])`；`trayProxyGroupStyle == "submenu"` 时整体收进"代理分组"子菜单；每组的子菜单含"延迟测试"、分隔线、各节点勾选项，标签为 `名称   (123ms)` / `(Timeout)`）
  - 订阅配置子菜单
  - 打开目录子菜单（应用目录 / 工作目录 `work` / 内核目录 / 日志目录 `logs`；内核目录在打包时为 exe 同级目录，dev 模式为 `extra/sidecar`，实现成 `paths::core_dir`）
  - 复制环境变量（`envType` 多于一项时为子菜单）
  - 分隔线，轻量模式、重启应用、退出应用
  - 快捷键作为 accelerator 显示在菜单项上（Tauri 菜单的 accelerator 字符串格式与 Electron 相同）。
- 菜单动作：
  - 切换模式：先 `node_client::invoke("patchControledMihomoConfig", [{"mode": m}])`，再 `invoke("patchMihomoConfig", [{"mode": m}])`，然后 `events::notify` 发 `controledMihomoConfigUpdated` 和 `groupsUpdated`，最后重建菜单、刷新图标。
  - 系统代理：`invoke("triggerSysProxy", [enable])`，再 `invoke("patchAppConfig", [{"sysProxy":{"enable":enable}}])`，发 `appConfigUpdated`。失败时忽略，菜单和图标仍然要刷新。
  - TUN：开启时先 `invoke("checkMihomoCorePermissions", [])`。返回 false 时，Windows 调 `invoke("restartAsAdmin")`，其他平台调 `invoke("requestTunPermissions")`，失败则放弃；然后 `invoke("patchControledMihomoConfig", [{"tun":{"enable":true},"dns":{"enable":true}}])`。关闭时只调 `invoke("patchControledMihomoConfig", [{"tun":{"enable":false}}])`。完成后发 `controledMihomoConfigUpdated`。
  - 切换节点：`invoke("mihomoChangeProxy", [group, proxy])`；`autoCloseConnection` 开启时再调 `invoke("mihomoCloseAllConnections", [])`。
  - 延迟测试：`invoke("mihomoGroupDelay", [group, testUrl])`，然后发 `groupsUpdated`。
  - 切换订阅：`invoke("changeCurrentProfile", [id])`，然后发 `profileConfigUpdated`。
  - 复制环境变量：调用 `copy_env(type)`（见下文）。
  - 轻量模式：`invoke("quitWithoutCore", [])`。Node 会启动一个独立的内核并自行退出，Rust 收到 Node 退出后也退出。实现方法：在 `sidecar` 里记录"轻量模式中"的标志，子进程退出时如果标志为真，就调用 `app.exit(0)`。
  - 重启：`app.request_restart()`。退出：`app.exit(0)`。
- 托盘点击：macOS 和 Windows 上，左键默认 `trigger_main_window`，右键弹出菜单；`swapTrayClick` 时反过来。用 `set_show_menu_on_left_click(swap)`，配合 `TrayIconEvent::Click{button,..}` 实现。每次弹出菜单前都要重建菜单（数据要实时）。Linux 只能左键弹菜单。
- 图标：
  - 状态色：系统代理和 TUN 都开为 red，只开系统代理为 blue，只开 TUN 为 green，都关为 white。`disableTrayIconColor` 时固定 white。
  - macOS 用 `resources/iconTemplate.png`（模板图）；其他平台用 `resources/icon{,_blue,_green,_red}.png`。图片通过 `include_bytes!` 嵌入，并用 `tauri::image::Image::from_bytes` 加载（`image-png` feature 已启用）。
  - 自定义图标：`customTrayIcons` 和 `customTrayIcon` 的回退规则与 `getCustomTrayIconForStatus` 一致，支持 `data:image/...;base64,` 和文件路径两种来源，加载失败就用默认图标。
  - tooltip 与 `updateTrayToolTip` 一致。
- 流量图标：前端在 macOS 上通过 `ipcSend('trayIconUpdate', pngDataUrl, enabled)` 推送图标。迁移后在 `bridge.send` 的 Tauri 分支里，把 `trayIconUpdate` 路由到 Rust 命令 `tray_traffic_icon(png: String, enabled: bool)`，其余 send 仍走 Node。`enabled` 时设为模板图并记下状态，此后状态刷新时不再覆盖图标；关闭时恢复普通状态图标。
- 前端 `ipcSend('updateTrayMenu')` 同样路由到 Rust `update_tray_menu`。
- `disableTray` 为 true 时启动时不显示托盘。

**迁到 Rust 的 channel（加入 rust-routes）**

| channel                   | 参数                          | Rust 命令                                 |
| ------------------------- | ----------------------------- | ----------------------------------------- |
| `showTrayIcon`            | —                             | `show_tray_icon`                          |
| `closeTrayIcon`           | —                             | `close_tray_icon`（`set_visible(false)`） |
| `updateTrayIcon`          | —                             | `update_tray_icon`                        |
| `updateTrayIconImmediate` | `sysProxyEnabled, tunEnabled` | `update_tray_icon_immediate`              |
| `copyEnv`                 | `type`                        | `copy_env`                                |

`copy_env` 的文本格式与 `tray.ts` 的 `copyEnv` 完全一致（bash/cmd/powershell/fish/nushell），proxyUrl 为 `http://{sysProxy.host 或 127.0.0.1}:{mixed-port}`。剪贴板用 `tauri-plugin-clipboard-manager`。

Dock 图标（macOS）：启动时如果 `useDockIcon == false`，调用 `app.set_dock_visibility(false)`。主窗口隐藏时隐藏 Dock、显示时恢复的逻辑，放在 `commands::show_main` 和关闭事件里，只在 `useDockIcon == false` 时生效。

### 3b：全局快捷键和悬浮窗

**快捷键**（`src-tauri/src/shortcut.rs`）

- `register_shortcut(old, new, action) -> Result<bool, String>`：先注销 old（非空时），new 为空直接返回 true。按 action 注册，行为与 `shortcut.ts` 一致。动作通过 3a 的 node_client 实现；需要提示的动作用 `tauri-plugin-notification` 弹通知，标题取 `i18n::t`。
- 启动时注册 `config.yaml` 中所有非空的 `*Shortcut`（对应 `initShortcut`）。
- 快捷键格式：前端生成的是 Electron accelerator 字符串（`Ctrl`、`Shift`、`Command`、`Super`、`Alt`，以及 `numadd` 等小键盘写法）。需要实现 `to_tauri_accelerator`，把 Electron 写法转成 global-hotkey 能解析的格式，并写单元测试覆盖：`Command+Shift+A`、`Ctrl+Alt+F1`、`Super+numadd`、`Alt+Space`、`Shift+Up`。
- 注册失败返回 Ok(false)。

**悬浮窗**

- `floating` 窗口在 `tauri.conf.json` 里已有定义，页面是 `floating.html`。
- `show_floating_window`、`close_floating_window`、`trigger_floating_window` 的行为与 `floatingWindow.ts` 一致：显示/隐藏窗口，并通过 node_client 调 `patchAppConfig({showFloatingWindow: bool})`。关闭悬浮窗时，如果托盘被禁用，就强制恢复托盘，同时写 `disableTray: false`。
- `show_context_menu`：在悬浮窗上弹出托盘同款菜单（`window.popup_menu`）。
- 启动时 `showFloatingWindow == true` 就显示悬浮窗。
- 窗口位置的记忆暂不实现。
- 前端 `ipcSend('updateFloatingWindow')` 路由到 Rust，Rust 向悬浮窗发出 `controledMihomoConfigUpdated` 和 `appConfigUpdated`（`emit_to("floating", ...)`）。

**迁到 Rust 的 channel**：`registerShortcut`、`showFloatingWindow`、`closeFloatingWindow`、`showContextMenu`。Phase 1 已有的 `show_floating_window`、`hide_floating_window` 命令合并进新实现。

### 3a/3b 共同要求

- 从 `src/node-backend/handlers.ts` 删掉已迁走的 channel 及无用的 import。`tray-shim`、`floating-window-shim` 仍要保留，因为 `src/main` 内部还在引用它们。
- 纯逻辑必须有单元测试：菜单标签格式化、图标状态选择、自定义图标回退、env 文本、i18n 回退、accelerator 转换、配置读取默认值。
- 验证：`cargo fmt`、`cargo clippy --all-targets`（零警告）、`cargo test`、`pnpm exec vitest run`、`pnpm run format:check && pnpm run lint:check && pnpm run typecheck`、`pnpm run build:node`、`cargo build`。

---

## 阶段 4：系统代理、PAC、SSID、开机启动、DNS、TUN 权限

### 所有权划分

这些模块在 Node 内部也被调用（`manager.ts`、`lifecycle.ts`、`init.ts`、`entry.ts` 的退出清理）。调用方是前端 handler 的部分迁到 Rust。Node 内部的调用改成通过 Rust 回调的 HTTP 接口走 Rust 实现，保证同一时刻只有一份实现在改系统状态。

**Rust → Node 的反向通道**：Rust 在 `127.0.0.1` 上起一个只接受本机连接的 HTTP 服务（随机端口 + 随机 token，经环境变量 `RUST_BRIDGE_PORT`、`RUST_BRIDGE_TOKEN` 传给 Node）。Node 端新建 `src/node-backend/rust-bridge.ts`：`rustInvoke(command, args)` 调用 `POST /invoke/{command}`，header `X-Bridge-Token` 带 token，body 是 JSON 对象。这样 Node 内部调用 `triggerSysProxy` 等函数时，esbuild 会把这些模块重定向到调用 Rust 的 shim（参考现有 `build.ts` 的 onResolve 写法）。

### 4a：系统代理和 PAC（Rust 实现）

- `src-tauri/src/sysproxy.rs`，行为对照 `src/main/sys/sysproxy.ts`：
  - `trigger_sys_proxy(enable, only_if_online_or_force)`：串行队列（`tokio::sync::Mutex`）；离线且非 force 时 5 秒后重试，后来的调用会取消之前排队的重试（序号判断，与 TS 一致）。
  - 启用：先禁用再启用。macOS 调 helper：通过 `/tmp/mihomo-party-helper.sock` 上的 HTTP，`POST /pac {url}` 或 `POST /global {host, port, bypass}`，禁用是 `GET /off`。Windows/Linux 用 `sysproxy` crate（0.3），其中 auto 对应 `Autoproxy`，manual 对应 `Sysproxy`。
  - Unix socket 上的 HTTP 用 `hyper` + `hyperlocal`，或者用 `tokio::net::UnixStream` 手写一个最小的 HTTP/1.1 请求（请求很简单，后者依赖更少，优先选它）。超时可配置。
  - helper 修复逻辑（`helperRequest` 的重试、`startHelperService`、`requestSocketRecreation`）按原样移植，`osascript` 用 `std::process::Command` 加参数数组调用，不要拼 shell 字符串，除非 TS 里本来就要传给 `do shell script`（这时要沿用 TS 的 `shellQuote` 写法）。
  - bypass 默认值和 TS 的 `defaultBypass` 一致；Windows 用 `;` 拼接，其他平台用 `,`。
  - `sysProxy.host`、`mode`、`bypass`、`pacScript` 从 `config.yaml` 读，`mixed-port` 从 `mihomo.yaml` 读（扩展 `app_config.rs`）。
- `src-tauri/src/pac.rs`：PAC 服务。用 tokio TcpListener 写一个最小 HTTP 服务，任何请求都返回 `Content-Type: application/x-ns-proxy-autoconfig` 和脚本内容。端口从 10000 起找第一个可用的；绑定地址是 `sysProxy.host` 或 `127.0.0.1`。默认脚本与 `resolve/server.ts` 一致，`%mixed-port%` 要替换成实际端口。只在 `mode == "auto"` 时启动；`stop` 时关掉 listener。
- 在线判断：存在非回环且非 link-local 的网卡地址就算在线（用 `if-addrs`），与 shim 的 `net.isOnline` 一致。
- `triggerSysProxy` channel 对应 `triggerSysProxyChecked`：开启前要确认内核确实在 `mixed-port` 上监听，否则返回错误，错误文本取 i18n 的 `mihomo.error.coreNotRunning` 或 `mihomo.error.mixedPortUnavailable`（`{{port}}` 插值）。确认的方法是通过 node_client 调 `getRuntimeConfig`（一个新的 Node handler，返回内核 `/configs`。如果不存在就新增，名字叫 `mihomoRuntimeConfig`，在 handlers.ts 里包一层 `getMihomoRuntimeConfig`），比较 `mixed-port`，重试 2 次，间隔分别为 300ms、600ms。
- Node 内部的 `triggerSysProxy`（来自 manager、init、entry）改走 rust-bridge 的 `trigger_sys_proxy`。
- 托盘和快捷键里切换系统代理时，直接调 Rust 函数，不再经过 node_client。
- 前端 channel `triggerSysProxy` 加入 rust-routes。
- 在 Rust 的 `RunEvent::Exit` 里，先关系统代理（force，helper 超时 750ms），再停 Node。Node `entry.ts` 退出清理里的 `triggerSysProxy(false)` 删除，因为它已经由 Rust 负责。

### 4b：开机启动、TUN 权限、SSID、DNS

- `src-tauri/src/autorun.rs`：`check_auto_run`、`enable_auto_run`、`disable_auto_run`，各平台行为与 `sys/autoRun.ts` 一致。macOS 用 osascript 的 login item，参数里的 `.app` 路径取当前 exe。Windows 的计划任务 XML 和注册表兜底照搬 TS。Linux 写 `~/.config/autostart/mihomo-party.desktop`。
- `src-tauri/src/permissions.rs`：
  - `check_mihomo_core_permissions`：macOS/Linux 检查内核文件的 setuid 位且属主为 root，Windows 检查是否为管理员。
  - `grant_tun_permissions`：内核名白名单、路径校验、osascript 或 pkexec，与 TS 一致。
  - `check_admin_privileges`：Windows 用 `fltmc`，失败再试 `net session`，结果缓存；非 Windows 返回 true。
  - `check_high_privilege_core`、`request_tun_permissions`、`restart_as_admin`（Windows 用 PowerShell 提权后再 `app.exit(0)`；重启前通过 node_client 调 `stopCore`）。
  - `show_tun_permission_dialog` 和 `show_error_dialog` 用 `tauri-plugin-dialog` 的阻塞消息框，文案取 i18n。
  - 内核路径用 `paths::core_dir()` 加内核名（Windows 加 `.exe`）。内核名从 `config.yaml` 的 `core` 读，默认 `mihomo`。
  - Node 内部对这些函数的调用（manager、permissions 的 startup 校验）改走 rust-bridge。
- `src-tauri/src/ssid.rs`：
  - 获取 SSID 的方式按平台处理：macOS 先用 airport，再用 networksetup；Windows 用 netsh；Linux 用 iwconfig。
  - macOS 用 `scutil -w State:/Network/Global/IPv4` 监听网络变化，进程每次退出后防抖 500ms 再检测，然后重启监听，两次重启至少间隔 1 秒。其他平台每 15 秒轮询一次。
  - 切换逻辑与 `handleSSIDChange` 一致，所有写操作都经 node_client：`patchAppConfig`、`patchControledMihomoConfig`、`patchMihomoConfig`、`changeCurrentProfile`。执行后发出对应事件，并刷新托盘。
  - 启动时由 Rust 开启 SSID 监听；Node `init()` 里的 `startSSIDCheck` 不再被 Tauri 调用（Tauri 只调用了 `initBasic`，这点已经确认）。
- `src-tauri/src/dns.rs`：`set_public_dns`、`recover_dns(force, timeout)`，仅 macOS，行为与 `core/dns.ts` 一致：获取默认网卡和服务，优先走 helper 的 `POST /dns {service, dns}`，失败时用 osascript 兜底；带 timeout 时不兜底。`originDNS` 的读写经 node_client 调 `patchAppConfig`。Node manager 里的 `setPublicDNS`、`recoverDNS` 改走 rust-bridge。

**迁到 Rust 的 channel**：`triggerSysProxy`、`checkAutoRun`、`enableAutoRun`、`disableAutoRun`、`checkTunPermissions`、`grantTunPermissions`、`manualGrantCorePermition`、`checkAdminPrivileges`、`restartAsAdmin`、`checkMihomoCorePermissions`、`requestTunPermissions`、`checkHighPrivilegeCore`、`showTunPermissionDialog`、`showErrorDialog`。

### 已知问题（单独修，不在本阶段）

- 打包后的 app 资源里没有 `party.mihomo.helper.plist`，helper 自动修复会失败。只有 helper 已安装的机器不受影响。

---

## 提速：改为分层整体迁移（取代 4b–7 的逐模块方案）

逐模块迁移需要在 Node 和 Rust 之间来回搭桥，迁完再拆掉，很浪费。剩下的 105 个 handler 改为按依赖分层，整层迁到 Rust。每层完成后，Node 里对应的 handler 直接删除；Node 内部还要调用这层功能的地方，统一用 shim 改为走 rust-bridge。最后一层完成时删除整个 node-backend。

每层完成后的验证：`cargo clippy`（零警告）、`cargo test`、vitest、format/lint/typecheck、`build:node`、`cargo build`。不做手工 GUI 测试。

### L1：配置层（config + 运行配置生成 + mihomo API）

- **Rust 模块**：`config/{app,mihomo,profile,override,plugin}.rs`、`factory.rs`、`mihomo_api.rs`、`merge.rs`、`yaml.rs`、`template.rs`
- **配置文件**：`config.yaml`、`mihomo.yaml`、`profile.yaml`、`override.yaml`、`plugin.yaml`。Rust 持有内存缓存，所有写入都要串行化（每个文件一把 `tokio::sync::Mutex`），用原子写入。默认值照搬 `template.ts`，补默认值的方式与 `deepMerge` 一致，`merge.ts` 的 `+key`、`key+`、`key!`、`<key>` 语义也要一致。
- **YAML**：用 `serde_yaml_ng` 读写成 `serde_json::Value`，好保持任意字段原样往返。`yaml.ts` 的 `short-id` 预处理也要照搬。
- **运行配置生成（factory）**：顺序与 `factory.ts` 一致：读取 profile → 依次应用 override（yaml 用 deepMerge，js 用 rquickjs 执行 `main(config)`，日志写到 `override/{id}.log`）→ 注入 controled 配置 → 写入工作目录的 `config.yaml`。JS 运行时用 `rquickjs`（开启 `futures` 之外的默认 features），`console.log/info/error/debug` 映射为日志写入。
- **订阅下载（createProfile）**：用 reqwest，按需通过本地 mixed-port 代理；支持 UA、Authorization、超时，直连失败时回退到代理；解析 `subscription-userinfo` 响应头；age 解密用 `age` crate。
- **mihomo API**：通过 Unix socket（Windows 上是命名管道）发 HTTP，复用 4a 的最小 HTTP 客户端。实现 `/configs`、`/proxies`、`/group/*/delay`、`/providers/*`、`/rules`、`/connections`、`/upgrade/*`、`/version`、smart 相关接口；测速并发上限为 8。
- **事件流**：内核的 traffic、memory、logs、connections WebSocket 由 Rust 连接，用 `tokio-tungstenite` 加自定义 Unix socket 连接器，再通过 Tauri `emit` 推给前端，事件名保持 `mihomoTraffic` 等不变。前端 bridge 已经监听 Tauri 事件，所以 Node WS 那一路可以去掉。
- 配置变更后，按与 TS 相同的时机发出 `appConfigUpdated`、`controledMihomoConfigUpdated`、`profileConfigUpdated`、`groupsUpdated`、`rulesUpdated`。
- Node 侧 shim：`src/main/config`、`core/factory`、`core/mihomoApi` 改为走 rust-bridge，因为 Node 的 manager 在 L2 之前仍然依赖它们。

### L2：内核与系统（manager + process + 权限 + DNS + 开机启动 + SSID）

- 内核启停、就绪等待（输出日志匹配或 post-up hook）、pid 文件、自动重启、端口回退（对应 portFallback）、轻量模式，以及 4b 的全部内容。

### L3：外围（订阅定时更新、自动切换、运行健康、备份、Gist、插件、更新检查、主题下载、GitHub 内核安装、图标）

- 完成后删除 `src/node-backend`、shim、`build:node`、bun 和 sidecar 配置。
