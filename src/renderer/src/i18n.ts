import { initReactI18next } from 'react-i18next'
import i18n, { defaultConfig } from '../../shared/i18n'
import { getAppConfig } from './utils/ipc'
import { invoke } from './utils/bridge'

// 先用默认语言同步初始化，让组件首次渲染时就有翻译
// 等 getAppConfig 回来再切到用户实际选择的语言
i18n.use(initReactI18next).init(defaultConfig)

getAppConfig().then((config) => {
  if (config.language && config.language !== i18n.language) {
    i18n.changeLanguage(config.language)
  }
})

i18n.on('languageChanged', (lng) => {
  invoke('changeLanguage', lng)
})

export default i18n
