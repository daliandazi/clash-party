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

        // 阶段 4a：系统代理 / PAC 已迁到 Rust，Node 内部调用重定向到 rust-bridge shim
        build.onResolve({ filter: /sys\/sysproxy$/ }, (args) => {
          if (args.resolveDir.startsWith(mainDir)) {
            return { path: resolve(shimDir, 'sysproxy-shim.ts') }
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
