import { useEffect, useState, type Dispatch, type SetStateAction } from 'react'

export type QuickAccessKind = 'file' | 'folder'
export type QuickAccessItem = { id: string; path: string; name: string; kind: QuickAccessKind; addedAt: number; lastOpenedAt: number }
export const ITEMS_KEY = 'app-quick-access-items'
export const SETTINGS_KEY = 'app-quick-access-desktop'
export type DesktopSettings = { enabled: boolean; opacity: number; autoHide: boolean }

export function loadQuickAccessItems(): QuickAccessItem[] {
  try {
    const value = JSON.parse(localStorage.getItem(ITEMS_KEY) || '[]')
    return Array.isArray(value) ? value.filter((item): item is QuickAccessItem => item && typeof item.id === 'string' && typeof item.path === 'string' && typeof item.name === 'string' && ['file', 'folder'].includes(item.kind))
      .map(item => ({ ...item, addedAt: Number(item.addedAt) || 0, lastOpenedAt: Number(item.lastOpenedAt) || 0 })) : []
  } catch { return [] }
}

export function useQuickAccessItems() {
  const [items, setItems] = useState(loadQuickAccessItems)
  useEffect(() => {
    const sync = (event: StorageEvent) => { if (event.key === ITEMS_KEY || event.key === null) setItems(loadQuickAccessItems()) }
    window.addEventListener('storage', sync)
    return () => window.removeEventListener('storage', sync)
  }, [])
  // Read the shared list at mutation time so a second window cannot overwrite newer entries.
  const updateItems: Dispatch<SetStateAction<QuickAccessItem[]>> = value => {
    const next = typeof value === 'function' ? value(loadQuickAccessItems()) : value
    localStorage.setItem(ITEMS_KEY, JSON.stringify(next))
    setItems(next)
  }
  return [items, updateItems] as const
}

export function readDesktopSettings(): DesktopSettings {
  try {
    const value = JSON.parse(localStorage.getItem(SETTINGS_KEY) || '{}')
    return { enabled: value.enabled === true, opacity: Number.isFinite(value.opacity) ? Math.max(20, Math.min(100, value.opacity)) : 65, autoHide: value.autoHide !== false }
  } catch { return { enabled: false, opacity: 65, autoHide: true } }
}

export function useDesktopSettings() {
  const [settings, setSettings] = useState(readDesktopSettings)
  useEffect(() => {
    const sync = (event: StorageEvent) => { if (event.key === SETTINGS_KEY || event.key === null) setSettings(readDesktopSettings()) }
    window.addEventListener('storage', sync)
    return () => window.removeEventListener('storage', sync)
  }, [])
  const update = (patch: Partial<DesktopSettings>) => {
    const next = { ...readDesktopSettings(), ...patch }
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(next))
    setSettings(next)
  }
  return [settings, update] as const
}
