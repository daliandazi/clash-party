import React, { createContext, useCallback, useContext, useRef, useState } from 'react'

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

  return (
    <ToastContext.Provider value={show}>
      {children}
      <div className={`toast ${toast ? 'show' : ''}`}>{toast?.message ?? ''}</div>
    </ToastContext.Provider>
  )
}

export const usePopoverToast = (): ((message: string) => void) => useContext(ToastContext)
