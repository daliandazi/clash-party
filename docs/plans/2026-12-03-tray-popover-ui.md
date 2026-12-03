# 托盘弹窗新界面 实现计划

设计稿：`docs/design/tray-popover-demo.html`（已确认）。

## 目标

点击菜单栏托盘图标，在图标正下方弹出 360 × 620 的面板；面板就是整个 app 的界面（方案 A），
底部三个液态玻璃 tab：连接 / 订阅 / 设置。原主窗口保留给 Electron 构建，Tauri 不再显示它。

## 约束

- 只改 Tauri 路径；`src/main/**` 不动，Electron 构建继续用原 `index.html`。
- 性能：弹窗隐藏时 CPU 接近 0、所有动画暂停；可见时 < 5%；总内存 ≤ 130 MB。
- 系统原生玻璃（`NSGlassEffectView`）做窗口底；页面内只有当前节点卡片和 tab 栏用 `backdrop-filter`。
- 不做 GUI 自动化测试；逻辑放纯函数单测，UI 靠截图核对 + 用户手测。

## 架构

```
托盘图标点击 ──► Rust tray.rs ──► popover.rs::toggle(rect)
                                    ├─ 计算位置：图标中心对齐，限制在当前屏幕可见区域
                                    ├─ show + set_focus；失焦（Focused(false)）→ hide
                                    └─ 防抖：hide 后 250 ms 内的点击不重新打开
WebView `popover.html` ──► React PopoverApp
                            ├─ 连接页：开关 / 模式 / 当前节点卡片 / 按地区分组节点
                            ├─ 订阅页：剩余流量圆环 / 操作 / 订阅列表
                            └─ 设置页：分组列表，点进二级页（复用现有页面组件）
```

## 任务

### T1 Rust：弹窗窗口（`src-tauri/src/popover.rs`）

- 启动时创建隐藏的 `popover` 窗口：无边框、透明、不在 Dock、`alwaysOnTop`、可在全屏 Space 显示
  （`NSWindowCollectionBehavior` 加 `canJoinAllSpaces | fullScreenAuxiliary`，cfg macOS）。
- `toggle(app, icon_rect)`：纯函数 `popover_origin(icon_rect, screen_visible_rect, size)` 计算位置（单测：
  居中、贴右边缘、贴左边缘、多屏坐标）。
- 失焦自动隐藏；纯函数 `should_reopen(last_hidden_at, now)` 处理"点图标关闭又立刻打开"（单测）。
- 隐藏/显示时 emit `popoverVisibility`，前端据此暂停动画和数据轮询。
- 应用原生玻璃（复用 `glass.rs`）。
- 托盘左键（或交换后的右键）改为 `popover::toggle`；原右键菜单保留。

### T2 Rust：数据补齐

- `delay_cache` 增加每个节点最近 20 次历史（环形缓冲），命令 `get_delay_history(name)`；单测。
- 命令 `core_uptime_secs`：core_manager 记录内核就绪时间；单测时间计算。

### T3 前端：入口与基础

- 新增 `src/renderer/popover.html` + `src/popover.tsx`，Vite 多入口加 `popover`（只在 Tauri 构建）。
- `PopoverApp`：三 tab 路由、tab 栏组件、主题和网络状况色调（四层背景交叉淡入）。
- `visibilitychange` + `popoverVisibility` 事件 → 根节点加 `paused` 类，暂停动画；隐藏期间停 SWR 轮询。

### T4 前端：连接页

- 纯函数模块（全部单测）：
  - `networkTone(delay, connected)` → good / mid / bad / off
  - `qualityLabel(delay)`
  - `groupNodesByRegion(nodes, regions, selected)`：分组、组内按延迟、选中节点置顶、超时节点计数
  - 复用 `orderProxiesForDelayTest` 做测速顺序
- 组件：PowerButton、ModeSegment、NowCard（延迟 + 曲线 + 上下行）、RegionChips、NodeList。
- 数据：沿用 `useGroups` / `useControledMihomoConfig` / 流量事件；主组取 `节点选择`（第一个 Selector 组）。

### T5 前端：订阅页

- 纯函数 `subscriptionTone(remainRatio, daysLeft)`、`subscriptionSummary(item)`（单测）。
- 组件：UsageRing、SubActions（更新 / 编辑 / 覆写）、SubList（切换 / 添加）。
- 复用 `useProfileConfig`；编辑、覆写复用现有弹窗组件。

### T6 前端：设置页

- 分组：网络 / 活动 / 高级 / 应用；开关项直接改配置，其余项在弹窗内推入二级页，
  二级页复用现有 `pages/*`（连接、日志、规则、DNS、嗅探、覆写、资源、内核、通用设置）。
- 底部"退出 Clash Party"。

### T7 性能与收尾

- 构建 release 包，用 `ps` 记录弹窗隐藏 / 可见两种状态的 CPU 和内存，写进本文档。
- 托盘图标旁显示当前延迟（可在设置里关）。
- 全量验证：cargo fmt / clippy / test，pnpm format / lint / typecheck / vitest / build:fe，打包。

## 验证

每个任务完成即提交；纯函数都有单测；UI 用无头 Chrome 截图对照设计稿核对，最后交给用户手测。
