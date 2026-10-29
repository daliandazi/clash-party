# Node Backend 架构文档

## 概述

Node 后端是独立的 HTTP + WebSocket 服务器,负责处理所有业务逻辑(原 Electron main process 的核心功能)。

## 文件结构

```
src/node-backend/
├── build.ts                    # esbuild 构建脚本 (用 alias + plugin 重定向 electron 导入)
├── entry.ts                    # 入口,启动 HTTP 服务器
├── server.ts                   # Express HTTP API + WebSocket 事件广播
├── handlers.ts                 # 重新导出 src/main/ 的所有业务逻辑 handlers (148个)
├── electron-shim.ts            # 模拟 electron 模块 (app, ipcMain, net, session, dialog 等)
├── electron-toolkit-shim.ts    # 模拟 @electron-toolkit/utils
├── window-shim.ts              # 模拟 mainWindow/floatingWindow,将 webContents.send() 转发到 WebSocket
├── tray-shim.ts                # 模拟 resolve/tray 模块
└── floating-window-shim.ts     # 模拟 resolve/floatingWindow 模块
```

## 构建产物

```bash
dist/node-backend/
├── index.cjs         # 6.7MB 单文件 bundle (所有业务逻辑 + shims)
└── index.cjs.map     # source map
```

## API 端点

### HTTP

- `GET /api/health` — 健康检查,返回 `{status: "ok", handlers: 148}`
- `GET /api/handlers` — 列出所有已注册的 IPC handler channels
- `POST /api/invoke/:channel` — 调用指定 channel 的 handler
  - Request body: `{ args: [...] }`
  - Response: `{ result: ... }` 或 `{ invokeError: "..." }`

### WebSocket

- `ws://127.0.0.1:<port>/ws/events` — 实时事件推送
  - 所有 `mainWindow.webContents.send(channel, ...args)` 都会广播到这里
  - 消息格式: `{ channel: string, args: unknown[] }`
  - 前端需要订阅: mihomoTraffic, mihomoMemory, mihomoLogs, mihomoConnections,
    appConfigUpdated, profileConfigUpdated, controledMihomoConfigUpdated,
    groupsUpdated, rulesUpdated, autoProxySwitchUpdated 等

## 启动方式

```bash
NODE_BACKEND_PORT=19876 node dist/node-backend/index.cjs
# 输出: __PORT__=19876
```

如果不指定 PORT,会自动分配可用端口。

## Shim 设计

### electron-shim.ts

- `app.getPath()` → 返回 macOS 标准路径 (`~/Library/Application Support/...`)
- `ipcMain` → EventEmitter (handlers 在 server.ts 中注册)
- `net.request()` → 用 Node http/https 替代 Chromium 网络栈
- `session`, `dialog`, `shell`, `nativeTheme`, `nativeImage` → 空实现

### window-shim.ts

- `mainWindow.webContents.send()` → `broadcastEvent()` → WebSocket
- `showMainWindow()`, `closeMainWindow()` → 空操作 (Tauri 端处理)

## 已验证的功能

- ✅ 构建成功 (6.7MB bundle)
- ✅ HTTP 服务器启动 (127.0.0.1:19876)
- ✅ Health check 返回 148 handlers
- ✅ 所有业务逻辑 handlers 已注册 (mihomoVersion, getAppConfig, patchMihomoConfig 等)

## 下一步 (Phase 3: 前端适配)

1. 创建前端 bridge 层 (`src/renderer/src/utils/bridge.ts`)
   - 替换 `invoke()` 函数,路由到 HTTP POST /api/invoke/:channel
   - WebSocket 客户端,订阅实时事件,转发到 `ipcRenderer.on()` callbacks
2. 运行时检测模式 (Electron vs Tauri)
   - `window.electron` 存在 → Electron 模式,使用原 ipc.ts
   - `window.__TAURI__` 存在 → Tauri 模式,使用 bridge.ts 连接 Node 后端
3. Tauri command 层
   - 窗口操作 (show/hide/close/minimize/maximize/setAlwaysOnTop)
   - 系统功能 (open_path, open_external, get_node_backend_port)
   - 生命周期 (relaunch_app, quit_app)
