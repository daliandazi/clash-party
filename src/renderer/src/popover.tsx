import React from 'react'
import ReactDOM from 'react-dom/client'
import '@renderer/assets/popover.css'
import PopoverApp from '@renderer/popover/PopoverApp'
import PopoverErrorBoundary from './popover/popover-error-boundary'
import { AppConfigProvider } from './hooks/use-app-config'
import { ControledMihomoConfigProvider } from './hooks/use-controled-mihomo-config'
import { ProfileConfigProvider } from './hooks/use-profile-config'
import { OverrideConfigProvider } from './hooks/use-override-config'
import { PluginConfigProvider } from './hooks/use-plugin-config'
import { init } from './utils/init'

const isMock = import.meta.env.DEV || new URLSearchParams(window.location.search).has('mock')

async function bootstrap(): Promise<void> {
  if (isMock && !window.__TAURI__) {
    const { setupMockBridge } = await import('./popover/dev-mock')
    setupMockBridge()
  }
  // platform / version 等全局信息（TUN 授权流程按平台分支）
  await init().catch(() => {})

  ReactDOM.createRoot(document.getElementById('root') as HTMLElement).render(
    <React.StrictMode>
      <PopoverErrorBoundary>
        <AppConfigProvider>
          <ControledMihomoConfigProvider>
            <ProfileConfigProvider>
              <OverrideConfigProvider>
                <PluginConfigProvider>
                  <PopoverApp />
                </PluginConfigProvider>
              </OverrideConfigProvider>
            </ProfileConfigProvider>
          </ControledMihomoConfigProvider>
        </AppConfigProvider>
      </PopoverErrorBoundary>
    </React.StrictMode>
  )
}

void bootstrap()
