# Rust 后端迁移计划（去除 Node.js 依赖）

**目标：** 把 `src/node-backend`（打包后的 64MB Node sidecar）承担的全部业务逻辑迁到 Tauri 的 Rust 进程里，最终安装包和运行时都不再包含 Node.js。

**架构：** 迁移期间 Rust 和 Node 并存。前端统一走 `bridge.invoke(channel)`：channel 已在 Rust 注册的，走 Tauri `invoke`；其余继续走 Node HTTP。按模块逐批切换，每批独立可发布。全部切完后删除 Node sidecar 和 shim。

**技术栈：** Tauri 2.12、tokio、serde / serde_yaml_ng、reqwest、tokio-tungstenite、rquickjs（JS 覆写脚本）、现有 Tauri 插件（dialog、opener 等）。

---

## 不变的约束

- 数据目录沿用 Tauri `app_data_dir()`。它和现在传给 Node 的 `NODE_BACKEND_DATA_DIR` 是同一个目录，文件名和 YAML 格式保持不变，用户数据无需迁移。
- 前端 channel 名称和参数顺序保持不变。参数映射集中在 `src/renderer/src/utils/rust-routes.ts`。
- 每一批完成后都要通过：`cargo clippy`、`cargo test`、`pnpm run format:check && pnpm run lint:check && pnpm run typecheck`、`pnpm exec vitest run`、`pnpm run build:fe`。

## 关键风险：配置缓存一致性

Node 在内存里缓存了 `config.yaml`、`mihomo.yaml`、`profile.yaml`、`override.yaml`，`src/main` 下有 34 个文件读取这些缓存。如果 Rust 直接写 YAML 文件，Node 的缓存就会过期。

`patchControledMihomoConfig` 和 `changeCurrentProfile` 写完配置后还要生成运行配置、热更新内核，这些副作用都在 Node 里。

所以配置写入的所有权必须和内核管理（core manager、factory）一起迁移（阶段 3）。阶段 2 只迁移只读接口，以及没有副作用的文件读写。

## 阶段划分

| 阶段 | 内容                                                                                                                 | 迁出的 Node 模块                                                                                                                                                      |
| ---- | -------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0 ✅ | 删除 Sub-Store                                                                                                       | `resolve/server.ts`（部分）、`core/subStoreApi.ts`                                                                                                                    |
| 1    | 路由层，以及窗口和系统类命令                                                                                         | `window-shim` 的 noop、`sys/misc.ts`（部分）                                                                                                                          |
| 2    | 路径模块，只读配置，无副作用的文件读写（规则、覆写、主题、运行配置字符串）                                           | `utils/dirs.ts`、`resolve/theme.ts`（部分）                                                                                                                           |
| 3    | 配置写入、profile 生成（factory，JS 覆写用 rquickjs）、内核进程管理、mihomoApi、流量/日志/连接事件流（Tauri `emit`） | `config/*`、`core/factory.ts`、`core/manager.ts`、`core/process.ts`、`core/mihomoApi.ts`、`resolve/trafficMonitor.ts`                                                 |
| 4    | 系统代理、PAC、TUN 权限、DNS、SSID、开机启动                                                                         | `sys/*`、`core/permissions.ts`、`core/dns.ts`、`resolve/server.ts`                                                                                                    |
| 5    | 托盘菜单、悬浮窗、快捷键、主题注入、深链接                                                                           | `resolve/tray.ts`、`resolve/floatingWindow.ts`、`resolve/shortcut.ts`、`deeplink.ts`                                                                                  |
| 6    | 定时任务：订阅更新、自动切换、运行健康、备份（WebDAV/本地/Gist）、插件、更新检查                                     | `core/profileUpdater.ts`、`core/autoProxySwitch.ts`、`core/runtimeHealth.ts`、`resolve/backup.ts`、`resolve/gistApi.ts`、`resolve/plugin/*`、`resolve/autoUpdater.ts` |
| 7    | 删除 `src/node-backend`、shim、`build:node`/bun，以及 sidecar 配置                                                   | —                                                                                                                                                                     |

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
