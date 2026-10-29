import { Tooltip } from '@heroui/react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { useControledMihomoConfig } from '@renderer/hooks/use-controled-mihomo-config'
import { useGroups } from '@renderer/hooks/use-groups'
import { mihomoCloseAllConnections, patchMihomoConfig, updateTrayIcon } from '@renderer/utils/ipc'
import { useTranslation } from 'react-i18next'
import { send as ipcSend } from '../../utils/bridge'

interface Props {
  iconOnly?: boolean
}

const MODES: OutboundMode[] = ['rule', 'global', 'direct']

const OutboundModeSwitcher: React.FC<Props> = ({ iconOnly }: Props) => {
  const { t } = useTranslation()
  const { controledMihomoConfig, patchControledMihomoConfig } = useControledMihomoConfig()
  const { mutate: mutateGroups } = useGroups()
  const { appConfig } = useAppConfig()
  const { autoCloseConnection = true } = appConfig || {}
  const { mode } = controledMihomoConfig || {}

  const onChangeMode = async (next: OutboundMode): Promise<void> => {
    await patchControledMihomoConfig({ mode: next })
    await patchMihomoConfig({ mode: next })
    if (autoCloseConnection) {
      await mihomoCloseAllConnections()
    }
    mutateGroups()
    ipcSend('updateTrayMenu')
    await updateTrayIcon()
  }

  if (!mode) return null

  if (iconOnly) {
    return (
      <div className="outbound-segmented flex-col px-1 py-1 gap-0.5">
        {MODES.map((m) => (
          <Tooltip key={m} content={t(`sider.cards.outbound.${m}`)} placement="right">
            <button
              className={`outbound-seg ${mode === m ? 'outbound-seg--active' : ''}`}
              onClick={() => onChangeMode(m)}
            >
              {m[0].toUpperCase()}
            </button>
          </Tooltip>
        ))}
      </div>
    )
  }

  return (
    <div className="outbound-segmented mx-1 my-1">
      {MODES.map((m) => (
        <button
          key={m}
          className={`outbound-seg ${mode === m ? 'outbound-seg--active' : ''}`}
          onClick={() => onChangeMode(m)}
        >
          {t(`sider.cards.outbound.${m}`)}
        </button>
      ))}
    </div>
  )
}

export default OutboundModeSwitcher
