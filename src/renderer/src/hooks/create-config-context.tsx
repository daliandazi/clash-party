import React, { createContext, useContext, ReactNode, useCallback, useEffect } from 'react'
import { useTranslation } from 'react-i18next'
import { showError } from '@renderer/utils/error-display'
import useSWR, { KeyedMutator } from 'swr'
import { on as ipcOn, removeListener as ipcRemoveListener, send as ipcSend } from '../utils/bridge'

interface ConfigContextValue<T> {
  config: T | undefined
  mutate: KeyedMutator<T>
}

interface CreateConfigContextOptions<T> {
  swrKey: string
  fetcher: () => Promise<T>
  ipcEvent: string
}

export function createConfigContext<T>(options: CreateConfigContextOptions<T>) {
  const { swrKey, fetcher, ipcEvent } = options
  const Context = createContext<ConfigContextValue<T> | undefined>(undefined)

  const Provider: React.FC<{ children: ReactNode }> = ({ children }) => {
    // SWR 会把 key 当第一个参数传给 fetcher；这里不传，避免 key 被当成 force 等参数
    const { data: config, mutate } = useSWR(swrKey, () => fetcher())

    useEffect(() => {
      const handler = (): void => {
        mutate()
      }
      ipcOn(ipcEvent, handler)
      return () => {
        ipcRemoveListener(ipcEvent, handler)
      }
    }, [mutate])

    return <Context.Provider value={{ config, mutate }}>{children}</Context.Provider>
  }

  const useConfig = (): ConfigContextValue<T> => {
    const context = useContext(Context)
    if (!context) {
      throw new Error(`useConfig must be used within Provider`)
    }
    return context
  }

  return { Provider, useConfig, Context }
}

interface ActionOptions {
  errorKey: string
  updateTray?: boolean
}

export function useConfigAction<T>(
  mutate: KeyedMutator<T>,
  action: () => Promise<void>,
  options: ActionOptions
): () => Promise<void> {
  const { t } = useTranslation()

  return useCallback(async () => {
    try {
      await action()
    } catch (e) {
      await showError(e, t(options.errorKey))
    } finally {
      mutate()
      if (options.updateTray) {
        ipcSend('updateTrayMenu')
      }
    }
  }, [mutate, action, t, options.errorKey, options.updateTray])
}
