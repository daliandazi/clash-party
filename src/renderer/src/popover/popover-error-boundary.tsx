import { Component, ReactNode } from 'react'

/**
 * 托盘弹窗专用的极简错误边界：不引入 HeroUI。
 */
class PopoverErrorBoundary extends Component<{ children: ReactNode }, { error: Error | null }> {
  state = { error: null as Error | null }

  static getDerivedStateFromError(error: Error): { error: Error } {
    return { error }
  }

  componentDidCatch(error: Error): void {
    console.error('[popover] render error', error)
  }

  render(): ReactNode {
    if (this.state.error) {
      return (
        <div style={{ padding: 16, fontFamily: 'system-ui', fontSize: 13 }}>
          界面出错了：{this.state.error.message}
        </div>
      )
    }
    return this.props.children
  }
}

export default PopoverErrorBoundary
