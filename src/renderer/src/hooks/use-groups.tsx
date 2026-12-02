import React, { createContext, useContext, ReactNode } from 'react'
import useSWR, { KeyedMutator } from 'swr'
import { mihomoGroups } from '@renderer/utils/ipc'
import { on as ipcOn, removeListener as ipcRemoveListener } from '../utils/bridge'

interface GroupsContextType {
  groups: IMihomoMixedGroup[] | undefined
  mutate: KeyedMutator<IMihomoMixedGroup[]>
  showHidden: boolean
  setShowHidden: React.Dispatch<React.SetStateAction<boolean>>
}

const GroupsContext = createContext<GroupsContextType | undefined>(undefined)

export const GroupsProvider: React.FC<{ children: ReactNode }> = ({ children }) => {
  const [showHidden, setShowHidden] = React.useState(false)
  const { data: groups, mutate } = useSWR<IMihomoMixedGroup[]>(
    ['mihomoGroups', showHidden],
    () => mihomoGroups(showHidden),
    {
      errorRetryInterval: 200,
      errorRetryCount: 10,
      refreshInterval: 30000,
      dedupingInterval: 15000,
      keepPreviousData: true,
      revalidateOnFocus: false
    }
  )

  React.useEffect(() => {
    const handler = (): void => {
      mutate()
    }
    ipcOn('groupsUpdated', handler)
    return (): void => {
      ipcRemoveListener('groupsUpdated', handler)
    }
  }, [mutate])

  return (
    <GroupsContext.Provider value={{ groups, mutate, showHidden, setShowHidden }}>
      {children}
    </GroupsContext.Provider>
  )
}

export const useGroups = (): GroupsContextType => {
  const context = useContext(GroupsContext)
  if (context === undefined) {
    throw new Error('useGroups must be used within an GroupsProvider')
  }
  return context
}
