import React, { createContext, useCallback, useContext, useEffect, useRef, useState } from 'react'
import { ERROR_EVENT } from '@renderer/utils/error-display'

interface ToastState {
  id: number
  message: string
}

const ToastContext = createContext<(message: string) => void>(() => {})

export const PopoverToastProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const [toast, setToast] = useState<ToastState | null>(null)
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null)

  const show = useCallback((message: string) => {
    if (timer.current) clearTimeout(timer.current)
    setToast({ id: Date.now(), message })
    timer.current = setTimeout(() => setToast(null), 1400)
  }, [])

  // 共享 hooks（use-app-config 等）写配置失败时通过全局事件报错，这里统一显示
  useEffect(() => {
    const onError = (e: Event): void => show(String((e as CustomEvent).detail ?? '出错了'))
    window.addEventListener(ERROR_EVENT, onError)
    return () => window.removeEventListener(ERROR_EVENT, onError)
  }, [show])

  return (
    <ToastContext.Provider value={show}>
      {children}
      <div className={`toast ${toast ? 'show' : ''}`}>{toast?.message ?? ''}</div>
    </ToastContext.Provider>
  )
}

export const usePopoverToast = (): ((message: string) => void) => useContext(ToastContext)
