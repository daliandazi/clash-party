/**
 * 弹窗通用控件（设置 tab 与各子页面共用）：分组、单元格、开关、子页面头部。
 * 子页面只用这些控件和 popover.css 里的类，保持视觉统一。
 */
import React, { memo } from 'react'
import { ChevronIcon, SettingsGlyph } from './icons'

export const Switch = memo(function Switch({
  on,
  onToggle,
  disabled
}: {
  on: boolean
  onToggle: () => void
  disabled?: boolean
}) {
  return (
    <button
      className={`switch ${on ? 'on' : ''}`}
      disabled={disabled}
      onClick={(e) => {
        e.stopPropagation()
        if (!disabled) onToggle()
      }}
      aria-pressed={on}
    />
  )
})

export interface CellProps {
  /** 左侧彩色图标（SettingsGlyph 名称）；子页面里可不传。 */
  glyph?: string
  color?: string
  title: React.ReactNode
  /** 标题下的灰色小字说明。 */
  sub?: React.ReactNode
  /** 右侧灰色取值文字（带箭头）。 */
  value?: React.ReactNode
  onClick?: () => void
  /** 自定义右侧内容（如 Switch），会替换 value + 箭头。 */
  right?: React.ReactNode
}

export const Cell = memo(function Cell({
  glyph,
  color,
  title,
  sub,
  value,
  onClick,
  right
}: CellProps) {
  const tail =
    right ??
    (onClick ? (
      <>
        {value !== undefined ? <span className="v">{value}</span> : null}
        <ChevronIcon />
      </>
    ) : value !== undefined ? (
      <span className="v">{value}</span>
    ) : null)
  return (
    <div
      className={`cell ${onClick ? '' : 'static'}`}
      onClick={onClick}
      role={onClick ? 'button' : undefined}
    >
      {glyph ? <SettingsGlyph name={glyph} color={color ?? '#8e8e93'} /> : null}
      <span className="t">
        {title}
        {sub ? <span className="sub">{sub}</span> : null}
      </span>
      {tail}
    </div>
  )
})

/** 一组卡片，可带组标题和底部说明。 */
export const Group: React.FC<{
  title?: string
  footer?: React.ReactNode
  children: React.ReactNode
}> = ({ title, footer, children }) => (
  <>
    {title ? <div className="group-title">{title}</div> : null}
    <div className="card">{children}</div>
    {footer ? <div className="group-foot">{footer}</div> : null}
  </>
)

/** 分段选择（如日志级别 / 主题）。 */
export function Segmented<T extends string>({
  value,
  options,
  onChange
}: {
  value: T
  options: { value: T; label: string }[]
  onChange: (v: T) => void
}): React.ReactElement {
  return (
    <div className="mini-seg">
      {options.map((o) => (
        <button
          key={o.value}
          className={o.value === value ? 'on' : ''}
          onClick={() => onChange(o.value)}
        >
          {o.label}
        </button>
      ))}
    </div>
  )
}

/** 搜索框。 */
export const SearchBox: React.FC<{
  value: string
  onChange: (v: string) => void
  placeholder?: string
}> = ({ value, onChange, placeholder }) => (
  <input
    className="search"
    value={value}
    placeholder={placeholder ?? '搜索'}
    onChange={(e) => onChange(e.target.value)}
    spellCheck={false}
  />
)

/** 空状态。 */
export const Empty: React.FC<{ children: React.ReactNode }> = ({ children }) => (
  <div className="empty">{children}</div>
)

/** 卡片内一行文本输入：左侧标题、右侧输入框。失焦或回车时才提交，避免每个字符都写配置。 */
export const TextField: React.FC<{
  label: string
  value: string
  placeholder?: string
  /** 密码类字段。 */
  secret?: boolean
  onCommit: (v: string) => void
}> = ({ label, value, placeholder, secret, onCommit }) => {
  const [draft, setDraft] = React.useState(value)
  React.useEffect(() => setDraft(value), [value])
  const commit = (): void => {
    if (draft !== value) onCommit(draft)
  }
  return (
    <label className="field">
      <span className="lb">{label}</span>
      <input
        className="txt"
        type={secret ? 'password' : 'text'}
        value={draft}
        placeholder={placeholder}
        spellCheck={false}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === 'Enter') (e.target as HTMLInputElement).blur()
        }}
      />
    </label>
  )
}

/** 卡片内一行数字输入：失焦或回车时按上下限纠正并提交。 */
export const NumberField: React.FC<{
  label: string
  value: number
  unit?: string
  min?: number
  max?: number
  onCommit: (v: number) => void
}> = ({ label, value, unit, min, max, onCommit }) => {
  const [draft, setDraft] = React.useState(String(value))
  React.useEffect(() => setDraft(String(value)), [value])
  const commit = (): void => {
    const raw = Number.parseInt(draft, 10)
    let next = Number.isFinite(raw) ? raw : value
    if (typeof min === 'number') next = Math.max(next, min)
    if (typeof max === 'number') next = Math.min(next, max)
    setDraft(String(next))
    if (next !== value) onCommit(next)
  }
  return (
    <label className="field">
      <span className="lb">{label}</span>
      <span className="num">
        <input
          type="number"
          inputMode="numeric"
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onBlur={commit}
          onKeyDown={(e) => {
            if (e.key === 'Enter') (e.target as HTMLInputElement).blur()
          }}
        />
        {unit ? <i>{unit}</i> : null}
      </span>
    </label>
  )
}

/** 多行列表输入（每行一项）：失焦时提交去空后的列表。 */
export const ListField: React.FC<{
  value: string[]
  placeholder?: string
  onCommit: (v: string[]) => void
}> = ({ value, placeholder, onCommit }) => {
  const joined = value.join('\n')
  const [draft, setDraft] = React.useState(joined)
  React.useEffect(() => setDraft(joined), [joined])
  return (
    <div className="ta-wrap">
      <textarea
        className="ta"
        rows={Math.min(Math.max(value.length, 2), 8)}
        value={draft}
        placeholder={placeholder}
        spellCheck={false}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={() => {
          const next = draft
            .split('\n')
            .map((s) => s.trim())
            .filter(Boolean)
          if (next.join('\n') !== joined) onCommit(next)
        }}
      />
    </div>
  )
}
