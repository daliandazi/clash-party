import React from 'react'

/** 内联 SVG 图标（描边风格，与设计稿一致）。 */

const base = {
  fill: 'none',
  stroke: 'currentColor',
  strokeWidth: 2,
  strokeLinecap: 'round' as const,
  strokeLinejoin: 'round' as const
}

export const PowerIcon: React.FC<{ size?: number }> = ({ size = 24 }) => (
  <svg
    viewBox="0 0 24 24"
    width={size}
    height={size}
    fill="none"
    strokeWidth={2.3}
    strokeLinecap="round"
  >
    <path d="M12 3.5v7.5" />
    <path d="M6.4 7.2a7.6 7.6 0 1 0 11.2 0" />
  </svg>
)

export const BoltIcon: React.FC = () => (
  <svg viewBox="0 0 24 24" fill="currentColor">
    <path d="M13 2 4 14h7l-1 8 9-12h-7z" />
  </svg>
)

export const CheckIcon: React.FC<{ size?: number }> = ({ size = 24 }) => (
  <svg
    viewBox="0 0 24 24"
    width={size}
    height={size}
    fill="none"
    strokeWidth={3.2}
    strokeLinecap="round"
    strokeLinejoin="round"
  >
    <path d="m5 12.5 4.5 4.5L19 7.5" />
  </svg>
)

export const ConnectIcon: React.FC = () => (
  <svg viewBox="0 0 24 24">
    <path d="M12 3.5v7" />
    <path d="M6.4 7.2a7.6 7.6 0 1 0 11.2 0" />
  </svg>
)

export const SubIcon: React.FC = () => (
  <svg viewBox="0 0 24 24">
    <rect x="4" y="3.5" width="16" height="17" rx="3.5" />
    <path d="M8 8.5h8M8 12h8M8 15.5h5" />
  </svg>
)

export const SettingsIcon: React.FC = () => (
  <svg viewBox="0 0 24 24">
    <path d="M4 7h10M18 7h2M4 17h4M12 17h8" />
    <circle cx="16" cy="7" r="2" />
    <circle cx="10" cy="17" r="2" />
  </svg>
)

export const UpdateIcon: React.FC = () => (
  <svg viewBox="0 0 24 24">
    <path d="M20 11a8 8 0 1 0-2.3 5.7" />
    <path d="M20 4v7h-7" />
  </svg>
)

export const EditIcon: React.FC = () => (
  <svg viewBox="0 0 24 24">
    <path d="M14 5l5 5-9 9H5v-5z" />
  </svg>
)

export const OverrideIcon: React.FC = () => (
  <svg viewBox="0 0 24 24">
    <path d="M4 7h10M18 7h2M4 17h4M12 17h8" />
    <circle cx="16" cy="7" r="2" />
    <circle cx="10" cy="17" r="2" />
  </svg>
)

export const ChevronIcon: React.FC = () => (
  <svg className="chev" viewBox="0 0 7 11">
    <path d="M1.5 1.5 5.5 5.5 1.5 9.5" />
  </svg>
)

/** 设置页小图标（实心圆形底 + 白色描边）。 */
const SETTINGS_ICONS: Record<string, React.ReactNode> = {
  globe: (
    <>
      <circle cx="12" cy="12" r="8" />
      <path d="M4 12h16M12 4a12 12 0 0 1 0 16M12 4a12 12 0 0 0 0 16" />
    </>
  ),
  tun: (
    <>
      <rect x="5" y="5" width="14" height="14" rx="3" />
      <path d="M9 12h6M12 9v6" />
    </>
  ),
  dns: <path d="M5 7h14M5 12h14M5 17h9" />,
  sniff: (
    <>
      <circle cx="11" cy="11" r="6" />
      <path d="m16 16 4 4" />
    </>
  ),
  conn: <path d="M7 7h11l-3-3M17 17H6l3 3" />,
  log: (
    <>
      <path d="M7 5h10M7 10h10M7 15h6" />
      <rect x="4" y="3" width="16" height="18" rx="3" />
    </>
  ),
  chart: <path d="M5 19V9M10 19V5M15 19v-7M20 19v-4" />,
  group: (
    <>
      <circle cx="6" cy="12" r="2" />
      <circle cx="18" cy="6" r="2" />
      <circle cx="18" cy="18" r="2" />
      <path d="M8 11l8-4M8 13l8 4" />
    </>
  ),
  rule: (
    <>
      <path d="M6 4h12v16H6z" />
      <path d="M9 9h6M9 13h6" />
    </>
  ),
  res: <path d="M4 7l8-4 8 4-8 4zM4 12l8 4 8-4M4 17l8 4 8-4" />,
  edit: <path d="M14 5l5 5-9 9H5v-5z" />,
  cpu: (
    <>
      <rect x="6" y="6" width="12" height="12" rx="2" />
      <path d="M9 3v3M15 3v3M9 18v3M15 18v3M3 9h3M3 15h3M18 9h3M18 15h3" />
    </>
  ),
  gear: (
    <>
      <circle cx="12" cy="12" r="3" />
      <path d="M12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6 7 7M17 17l1.4 1.4M5.6 18.4 7 17M17 7l1.4-1.4" />
    </>
  )
}

export const SettingsGlyph: React.FC<{ name: string; color: string }> = ({ name, color }) => (
  <span className="ico" style={{ background: color }}>
    <svg viewBox="0 0 24 24" style={base}>
      {SETTINGS_ICONS[name] ?? SETTINGS_ICONS.gear}
    </svg>
  </span>
)
