#!/usr/bin/env node
/**
 * 托盘弹窗无头截图脚本（不随产品发布）。
 *
 * 用法（先在仓库根目录执行 pnpm run build:fe，再用任意静态服务器托管 dist/renderer）：
 *   node scripts/screenshot-popover.mjs [baseURL] [outDir]
 * 默认 baseURL=http://127.0.0.1:8920，outDir=/tmp/popover-shots。
 *
 * 依次截取 连接/订阅/设置 × 浅色/深色 共 6 张，供与 docs/design/tray-popover-demo.html 对照。
 */

import { execFileSync } from 'node:child_process'
import { mkdirSync } from 'node:fs'
import { resolve } from 'node:path'

const CHROME =
  process.env.CHROME_BIN || '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'

const baseURL = process.argv[2] || 'http://127.0.0.1:8920'
const outDir = resolve(process.argv[3] || '/tmp/popover-shots')

const cases = [
  { tab: 0, theme: 'light', name: 'connect-light' },
  { tab: 0, theme: 'dark', name: 'connect-dark' },
  { tab: 1, theme: 'light', name: 'subscription-light' },
  { tab: 1, theme: 'dark', name: 'subscription-dark' },
  { tab: 2, theme: 'light', name: 'settings-light' },
  { tab: 2, theme: 'dark', name: 'settings-dark' },
  ...[
    'connections',
    'logs',
    'traffic',
    'network',
    'proxies',
    'autoswitch',
    'rules',
    'profiles',
    'overrides',
    'resources',
    'plugins',
    'general',
    'shortcuts',
    'backup',
    'mihomo',
    'sysproxy',
    'tun',
    'dns',
    'sniffer'
  ].map((sub) => ({
    tab: 2,
    theme: 'light',
    name: `sub-${sub}`,
    sub
  }))
]

mkdirSync(outDir, { recursive: true })

for (const c of cases) {
  const url = `${baseURL}/popover.html?mock&tab=${c.tab}&theme=${c.theme}${c.sub ? `&sub=${c.sub}` : ''}`
  const out = resolve(outDir, `${c.name}.png`)
  execFileSync(
    CHROME,
    [
      '--headless=new',
      // 等颜色过渡（0.8 s）和 mock 数据加载完再截图
      '--virtual-time-budget=4000',
      '--disable-gpu',
      '--hide-scrollbars',
      '--window-size=360,620',
      `--screenshot=${out}`,
      url
    ],
    { stdio: 'inherit' }
  )
  console.log(`wrote ${out}`)
}
