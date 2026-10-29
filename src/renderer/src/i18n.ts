import { initReactI18next } from 'react-i18next'
import i18n, { initI18n } from '../../shared/i18n'
import { getAppConfig } from './utils/ipc'
import { invoke } from './utils/bridge'

i18n.use(initReactI18next)

getAppConfig().then((config) => {
  initI18n({ lng: config.language })
})

i18n.on('languageChanged', (lng) => {
  invoke('changeLanguage', lng)
})

export default i18n
