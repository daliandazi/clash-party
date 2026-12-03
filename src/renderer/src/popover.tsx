import React from 'react'
import ReactDOM from 'react-dom/client'
import '@renderer/assets/popover.css'
import PopoverApp from '@renderer/popover/PopoverApp'
import BaseErrorBoundary from './components/base/base-error-boundary'
import { AppConfigProvider } from './hooks/use-app-config'
import { ControledMihomoConfigProvider } from './hooks/use-controled-mihomo-config'

ReactDOM.createRoot(document.getElementById('root') as HTMLElement).render(
  <React.StrictMode>
    <BaseErrorBoundary>
      <AppConfigProvider>
        <ControledMihomoConfigProvider>
          <PopoverApp />
        </ControledMihomoConfigProvider>
      </AppConfigProvider>
    </BaseErrorBoundary>
  </React.StrictMode>
)
