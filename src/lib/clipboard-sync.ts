import { invoke } from "@tauri-apps/api/core"

export interface ClipboardRecord {
  id: string
  content: string
  type: string
  timestamp: number
  pinned: boolean
  file_path: string | null
  file_name: string | null
  file_size: number | null
  smart_form: string | null
}

export function createClipboardReader() {
  let records = new Map<string, { revision: string; row: ClipboardRecord }>()
  let pending: Promise<ClipboardRecord[]> | undefined
  return function read(limit: number): Promise<ClipboardRecord[]> {
    const before = pending
    const load = async () => {
      // Serialize overlapping events so an older snapshot cannot overwrite a newer one.
      await before?.catch(() => undefined)
      const known = Object.fromEntries([...records].map(([id, item]) => [id, item.revision]))
      const { order, changed } = await invoke<{order: [string, string][]; changed: ClipboardRecord[]}>(
        "get_clipboard_changes", { limit, known },
      )
      const replacements = new Map(changed.map(row => [row.id, row]))
      const next = new Map(order.map(([id, revision]) => {
        const row = replacements.get(id) ?? records.get(id)?.row
        if (!row) throw new Error("剪贴板变更缺少记录，请重新加载。")
        return [id, { revision, row }]
      }))
      records = next
      return [...next.values()].map(item => item.row)
    }
    const current = load().finally(() => { if (pending === current) pending = undefined })
    pending = current
    return current
  }
}
