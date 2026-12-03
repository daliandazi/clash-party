import React from 'react'
import ReactDOM from 'react-dom/client'
import '@renderer/assets/popover.css'
import PopoverApp from '@renderer/popover/PopoverApp'
import PopoverErrorBoundary from './popover/popover-error-boundary'
import { AppConfigProvider } from './hooks/use-app-config'
import { ControledMihomoConfigProvider } from './hooks/use-controled-mihomo-config'
import { ProfileConfigProvider } from './hooks/use-profile-config'

const isMock = import.meta.env.DEV || new URLSearchParams(window.location.search).has('mock')

async function bootstrap(): Promise<void> {
  if (isMock && !window.__TAURI__) {
    const { setupMockBridge } = await import('./popover/dev-mock')
    setupMockBridge()
  }

  ReactDOM.createRoot(document.getElementById('root') as HTMLElement).render(
    <React.StrictMode>
      <PopoverErrorBoundary>
        <AppConfigProvider>
          <ControledMihomoConfigProvider>
            <ProfileConfigProvider>
              <PopoverApp />
            </ProfileConfigProvider>
          </ControledMihomoConfigProvider>
        </AppConfigProvider>
      </PopoverErrorBoundary>
    </React.StrictMode>
  )
}

void bootstrap()
