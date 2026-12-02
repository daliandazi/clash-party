import { resolve, dirname } from 'path'
import { fileURLToPath } from 'url'
import { build } from 'esbuild'

const __dirname = dirname(fileURLToPath(import.meta.url))
const projectRoot = resolve(__dirname, '../..')

const shimDir = resolve(projectRoot, 'src/node-backend')
const mainDir = resolve(projectRoot, 'src/main')

await build({
  entryPoints: [resolve(shimDir, 'entry.ts')],
  bundle: true,
  platform: 'node',
  target: 'node20',
  format: 'cjs',
  outfile: resolve(projectRoot, 'dist/node-backend/index.cjs'),
  sourcemap: true,
  minify: false,
  external: ['fsevents'],
  alias: {
    electron: resolve(shimDir, 'electron-shim.ts'),
    '@electron-toolkit/utils': resolve(shimDir, 'electron-toolkit-shim.ts')
  },
  plugins: [
    {
      name: 'redirect-electron-modules',
      setup(build) {
        // 拦截 window.ts 的导入，重定向到 window-shim
        build.onResolve({ filter: /\/window$/ }, (args) => {
          const resolved = resolve(dirname(args.resolveDir + '/' + args.path))
          const mainWindow = resolve(mainDir, 'window')
          if (resolved === mainWindow || args.path.endsWith('../window')) {
            if (args.resolveDir.startsWith(mainDir)) {
              return { path: resolve(shimDir, 'window-shim.ts') }
            }
          }
          return undefined
        })

        // 拦截 resolve/floatingWindow 的导入
        build.onResolve({ filter: /resolve\/floatingWindow$/ }, (args) => {
          if (args.resolveDir.startsWith(mainDir)) {
            return { path: resolve(shimDir, 'floating-window-shim.ts') }
          }
          return undefined
        })

        // 拦截 resolve/tray 的导入
        build.onResolve({ filter: /resolve\/tray$/ }, (args) => {
          if (args.resolveDir.startsWith(mainDir)) {
            return { path: resolve(shimDir, 'tray-shim.ts') }
          }
          return undefined
        })

        // L1：配置层已迁到 Rust，Node 内部对 config 的调用重定向到 rust-bridge shim
        const configShims: Array<[RegExp, string]> = [
          [/config\/app$/, 'config-app-shim.ts'],
          [/config\/controledMihomo$/, 'config-controled-mihomo-shim.ts'],
          [/config\/profile$/, 'config-profile-shim.ts'],
          [/config\/override$/, 'config-override-shim.ts'],
          [/config\/plugin$/, 'config-plugin-shim.ts'],
          [/config$/, 'config-shim.ts']
        ]
        for (const [pattern, shim] of configShims) {
          build.onResolve({ filter: pattern }, (args) => {
            // 仅拦截 src/main 内的调用方；node-backend 内 shim 自身导入原始实现时不重定向
            if (args.resolveDir.startsWith(mainDir)) {
              return { path: resolve(shimDir, shim) }
            }
            return undefined
          })
        }

        // 阶段 4a：系统代理 / PAC 已迁到 Rust，Node 内部调用重定向到 rust-bridge shim
        build.onResolve({ filter: /sys\/sysproxy$/ }, (args) => {
          if (args.resolveDir.startsWith(mainDir)) {
            return { path: resolve(shimDir, 'sysproxy-shim.ts') }
          }
          return undefined
        })

        // L1 part B：mihomo 内核 API / 事件流已迁到 Rust，Node 内部调用重定向到 shim
        build.onResolve({ filter: /core\/mihomoApi$/ }, (args) => {
          if (args.resolveDir.startsWith(mainDir)) {
            return { path: resolve(shimDir, 'mihomo-api-shim.ts') }
          }
          return undefined
        })

        // L1 part C：profile 生成（factory）与 smart override 已迁到 Rust
        build.onResolve({ filter: /core\/factory$/ }, (args) => {
          if (args.resolveDir.startsWith(mainDir)) {
            return { path: resolve(shimDir, 'factory-shim.ts') }
          }
          return undefined
        })

        build.onResolve({ filter: /config\/smartOverride$/ }, (args) => {
          if (args.resolveDir.startsWith(mainDir)) {
            return { path: resolve(shimDir, 'smart-override-shim.ts') }
          }
          return undefined
        })

        // L2 part A：内核进程管理已迁到 Rust，Node 内部对 manager/process 的调用重定向到 shim
        build.onResolve({ filter: /core\/manager$/ }, (args) => {
          if (args.resolveDir.startsWith(mainDir)) {
            return { path: resolve(shimDir, 'manager-shim.ts') }
          }
          return undefined
        })

        build.onResolve({ filter: /core\/process$/ }, (args) => {
          if (args.resolveDir.startsWith(mainDir)) {
            return { path: resolve(shimDir, 'process-shim.ts') }
          }
          return undefined
        })

        // L2 part B：权限 / DNS / 管理员 / 开机启动 / SSID 已迁到 Rust
        const sysShims: Array<[RegExp, string]> = [
          [/core\/permissions$/, 'permissions-shim.ts'],
          [/core\/dns$/, 'dns-shim.ts'],
          [/core\/admin$/, 'admin-shim.ts'],
          [/sys\/autoRun$/, 'autoRun-shim.ts'],
          [/sys\/ssid$/, 'ssid-shim.ts']
        ]
        for (const [pattern, shim] of sysShims) {
          build.onResolve({ filter: pattern }, (args) => {
            if (args.resolveDir.startsWith(mainDir)) {
              return { path: resolve(shimDir, shim) }
            }
            return undefined
          })
        }

        // L3 part A：订阅定时更新已迁到 Rust
        build.onResolve({ filter: /core\/profileUpdater$/ }, (args) => {
          if (args.resolveDir.startsWith(mainDir)) {
            return { path: resolve(shimDir, 'profileUpdater-shim.ts') }
          }
          return undefined
        })

        build.onResolve({ filter: /resolve\/server$/ }, (args) => {
          if (args.resolveDir.startsWith(mainDir)) {
            return { path: resolve(shimDir, 'server-shim.ts') }
          }
          return undefined
        })

        // native 模块 stub — macOS 上不需要这些
        const nativeStubs = ['sysproxy-rs', 'cpu-features', 'ssh2', 'file-icon', 'file-icon-info']
        build.onResolve({ filter: new RegExp(`^(${nativeStubs.join('|')})$`) }, (args) => {
          return { path: args.path, namespace: 'native-stub' }
        })
        build.onLoad({ filter: /.*/, namespace: 'native-stub' }, () => {
          return {
            contents:
              'module.exports = new Proxy({}, { get: (_, k) => (...args) => { /* no-op stub */ } })',
            loader: 'js'
          }
        })

        // icon.png?asset 处理 → 返回空字符串
        build.onResolve({ filter: /\?asset$/ }, () => {
          return { path: 'asset-stub', namespace: 'asset-stub' }
        })
        build.onLoad({ filter: /.*/, namespace: 'asset-stub' }, () => {
          return { contents: 'export default ""', loader: 'js' }
        })
      }
    }
  ],
  define: {
    'process.env.NODE_ENV': '"production"'
  },
  logLevel: 'info'
})

// eslint-disable-next-line no-console
console.log('Node backend built successfully.')
