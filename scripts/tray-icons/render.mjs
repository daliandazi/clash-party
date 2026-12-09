// 生成菜单栏托盘图标：src-tauri/icons/tray/{state}-{light|dark}.png（36×36，即 18pt@2x）。
// 用法：node scripts/tray-icons/render.mjs（需要本机装有 Google Chrome，用无头模式截透明 PNG）。
// 造型和状态在 owl-glyphs.js.txt 里改（浏览器脚本，渲染时内联进页面，不是模块）；改完重新跑一次，生成的 PNG 提交进仓库。
import { execFileSync } from 'node:child_process'
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, dirname } from 'node:path'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const outDir = join(here, '../../src-tauri/icons/tray')
const chrome = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
const glyphs = readFileSync(join(here, 'owl-glyphs.js.txt'), 'utf8')

// 状态 → 表情：已连接斗鸡眼 + 绿点；未连接半透明灰、半眯眼叼雪茄；TUN 墨镜 + 蓝点；出错红色 X 眼
const STATES = {
  on: ['derp', 'green', {}],
  off: ['chill', null, { dim: 1, cigar: 1 }],
  tun: ['shades', 'blue', {}],
  error: ['dead', null, { redEyes: 1 }]
}
// light = 浅色菜单栏（黑色图形），dark = 深色菜单栏（白色图形）
const INKS = { light: '#000', dark: '#fff' }
const PX = 36

mkdirSync(outDir, { recursive: true })
const work = mkdtempSync(join(tmpdir(), 'tray-icons-'))
try {
  for (const [state, [face, dot, opt]] of Object.entries(STATES)) {
    for (const [theme, ink] of Object.entries(INKS)) {
      const html = join(work, `${state}-${theme}.html`)
      writeFileSync(
        html,
        `<!doctype html><meta charset="utf-8"><style>html,body{margin:0;background:transparent}</style><body>` +
          `<script>${glyphs}\ndocument.body.innerHTML=owl(${JSON.stringify(face)},${PX},${JSON.stringify(ink)},${JSON.stringify(dot)},${JSON.stringify(opt)})</script>`
      )
      const png = join(outDir, `${state}-${theme}.png`)
      execFileSync(
        chrome,
        [
          '--headless=new',
          '--disable-gpu',
          '--hide-scrollbars',
          `--user-data-dir=${join(work, 'profile')}`,
          '--default-background-color=00000000',
          '--force-device-scale-factor=1',
          `--window-size=${PX},${PX}`,
          '--virtual-time-budget=1000',
          `--screenshot=${png}`,
          `file://${html}`
        ],
        { stdio: 'ignore' }
      )
      console.log('wrote', png)
    }
  }
} finally {
  rmSync(work, { recursive: true, force: true })
}
