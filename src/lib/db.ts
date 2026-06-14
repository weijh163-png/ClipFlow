import Database from "@tauri-apps/plugin-sql"
import type { Task } from "@/components/task-card"

let db: Database | null = null
let initialized = false
let dbPromise: Promise<Database> | null = null
let maintenanceScheduled = false

function scheduleIdleTask(task: () => void, delay = 1500) {
  if (typeof window === "undefined") {
    setTimeout(task, delay)
    return
  }

  const requestIdleCallback = (window as any).requestIdleCallback as ((cb: () => void, options?: { timeout: number }) => number) | undefined
  if (requestIdleCallback) {
    requestIdleCallback(task, { timeout: delay + 2000 })
    return
  }

  window.setTimeout(task, delay)
}

async function runClipboardMaintenance(d: Database) {
  try {
    const retentionDays = parseInt(localStorage.getItem("app-clipboard-retention-days") || "30")
    const cutoff = Date.now() - retentionDays * 86400000
    await d.execute("DELETE FROM clipboard_items WHERE timestamp < $1 AND pinned = 0", [cutoff])
  } catch (_) {}

  try {
    const maxItems = Math.max(10, Math.min(1000, parseInt(localStorage.getItem("app-clipboard-max-items") || "100")))
    const rows: any[] = await d.select("SELECT id FROM clipboard_items WHERE pinned = 0 ORDER BY timestamp DESC LIMIT -1 OFFSET $1", [maxItems])
    for (const row of rows) {
      await d.execute("DELETE FROM clipboard_items WHERE id = $1", [row.id])
    }
  } catch (_) {}
}

function scheduleClipboardMaintenance(d: Database) {
  if (maintenanceScheduled) return
  maintenanceScheduled = true
  scheduleIdleTask(() => {
    runClipboardMaintenance(d).catch(() => {})
  })
}

function initDb(): Promise<Database> {
  if (dbPromise) return dbPromise
  dbPromise = (async () => {
    db = await Database.load("sqlite:efficiency.db")
    await db.execute(`CREATE TABLE IF NOT EXISTS _migrations (version INTEGER PRIMARY KEY)`)
    const rows: any[] = await db.select("SELECT MAX(version) as v FROM _migrations")
    const currentVersion = rows[0]?.v || 0

    // 初始建表始终执行（幂等）
    await db.execute(`
      CREATE TABLE IF NOT EXISTS tasks (
        id TEXT PRIMARY KEY, title TEXT NOT NULL, description TEXT,
        deadline INTEGER NOT NULL, completed INTEGER DEFAULT 0,
        category TEXT DEFAULT 'general', priority TEXT,
        created_at INTEGER NOT NULL, links TEXT, images TEXT,
        repeat_cfg TEXT, reminder_cfg TEXT,
        is_important INTEGER DEFAULT 0, is_urgent INTEGER DEFAULT 0,
        is_tax_task INTEGER DEFAULT 0, tax_id TEXT
      )
    `)
    if (currentVersion < 1) {
      for (const col of ["is_important", "is_urgent", "is_tax_task", "tax_id"]) {
        try { await db.execute(`ALTER TABLE tasks ADD COLUMN ${col} TEXT`) } catch (_) {}
      }
    }
    await db.execute(`CREATE TABLE IF NOT EXISTS deleted_tax_log (tax_id TEXT PRIMARY KEY)`)
    await db.execute(`
      CREATE TABLE IF NOT EXISTS clipboard_items (
        id TEXT PRIMARY KEY, content TEXT NOT NULL, type TEXT NOT NULL,
        timestamp INTEGER NOT NULL, pinned INTEGER DEFAULT 0,
        file_path TEXT, file_name TEXT, file_size INTEGER, smart_form TEXT
      )
    `)
    if (currentVersion < 1) {
      for (const col of ["file_path", "file_name", "file_size", "smart_form"]) {
        try { await db.execute(`ALTER TABLE clipboard_items ADD COLUMN ${col} TEXT`) } catch (_) {}
      }
    }
    await db.execute(`
      CREATE TABLE IF NOT EXISTS snippets (
        id TEXT PRIMARY KEY, title TEXT NOT NULL, content TEXT NOT NULL,
        category TEXT, created_at INTEGER NOT NULL
      )
    `)
    if (currentVersion < 2) {
      try { await db.execute(`ALTER TABLE snippets ADD COLUMN category TEXT`) } catch (_) {}
    }

    if (currentVersion < 1) await db.execute("INSERT OR REPLACE INTO _migrations (version) VALUES (1)")
    if (currentVersion < 2) await db.execute("INSERT OR REPLACE INTO _migrations (version) VALUES (2)")

    initialized = true
    scheduleClipboardMaintenance(db)
    return db
  })()
  return dbPromise
}

async function getDb(): Promise<Database> {
  return initDb()
}

// === Tasks ===

function serializeTask(t: Task) {
  return {
    id: t.id, title: t.title, description: t.description || "",
    deadline: t.deadline.getTime(), completed: t.completed ? 1 : 0,
    category: t.category, priority: t.priority || null,
    created_at: t.createdAt?.getTime() || Date.now(),
    links: t.links ? JSON.stringify(t.links) : null,
    images: t.images ? JSON.stringify(t.images) : null,
    repeat_cfg: t.repeat ? JSON.stringify(t.repeat) : null,
    reminder_cfg: t.reminder ? JSON.stringify(t.reminder) : null,
    is_important: t.isImportant ? 1 : 0, is_urgent: t.isUrgent ? 1 : 0,
    is_tax_task: t.isTaxTask ? 1 : 0, tax_id: t.taxId || null,
  }
}

function deserializeTask(row: any): Task {
  return {
    id: row.id, title: row.title, description: row.description || undefined,
    deadline: new Date(row.deadline), completed: row.completed === 1,
    category: row.category || "general", priority: row.priority || undefined,
    createdAt: new Date(row.created_at),
    links: row.links ? JSON.parse(row.links) : undefined,
    images: row.images ? JSON.parse(row.images) : undefined,
    repeat: row.repeat_cfg ? JSON.parse(row.repeat_cfg) : undefined,
    reminder: row.reminder_cfg ? JSON.parse(row.reminder_cfg) : undefined,
    isImportant: row.is_important === 1, isUrgent: row.is_urgent === 1,
    isTaxTask: row.is_tax_task === 1, taxId: row.tax_id || undefined,
  }
}

export async function loadTasks(): Promise<Task[]> {
  const d = await getDb()
  const rows: any[] = await d.select("SELECT * FROM tasks ORDER BY created_at DESC")
  return rows.map(deserializeTask)
}

export async function saveTask(task: Task): Promise<void> {
  const d = await getDb(); const s = serializeTask(task)
  await d.execute(
    `INSERT OR REPLACE INTO tasks (id, title, description, deadline, completed, category, priority, created_at, links, images, repeat_cfg, reminder_cfg, is_important, is_urgent, is_tax_task, tax_id)
     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)`,
    [s.id, s.title, s.description, s.deadline, s.completed, s.category, s.priority, s.created_at, s.links, s.images, s.repeat_cfg, s.reminder_cfg, s.is_important, s.is_urgent, s.is_tax_task, s.tax_id]
  )
}

export async function isTaxTaskDeleted(taxId: string): Promise<boolean> {
  const d = await getDb()
  const rows: any[] = await d.select("SELECT tax_id FROM deleted_tax_log WHERE tax_id = $1", [taxId])
  return rows.length > 0
}

export async function markTaxTaskDeleted(taxId: string): Promise<void> {
  const d = await getDb()
  await d.execute("INSERT OR REPLACE INTO deleted_tax_log (tax_id) VALUES ($1)", [taxId])
}

export async function findTaskByTaxId(taxId: string): Promise<Task | null> {
  const d = await getDb()
  const rows: any[] = await d.select("SELECT * FROM tasks WHERE tax_id = $1", [taxId])
  return rows.length > 0 ? deserializeTask(rows[0]) : null
}

export async function deleteTaskFromDb(id: string): Promise<void> {
  const d = await getDb()
  await d.execute("DELETE FROM tasks WHERE id = $1", [id])
}

export async function saveAllTasks(tasks: Task[]): Promise<void> {
  const d = await getDb()
  await d.execute("DELETE FROM tasks")
  for (const t of tasks) {
    const s = serializeTask(t)
    await d.execute(
      `INSERT INTO tasks (id, title, description, deadline, completed, category, priority, created_at, links, images, repeat_cfg, reminder_cfg, is_important, is_urgent, is_tax_task, tax_id)
       VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)`,
      [s.id, s.title, s.description, s.deadline, s.completed, s.category, s.priority, s.created_at, s.links, s.images, s.repeat_cfg, s.reminder_cfg, s.is_important, s.is_urgent, s.is_tax_task, s.tax_id]
    )
  }
}

// === Clipboard ===

interface ClipboardItem {
  id: string; content: string; type: string; timestamp: number; pinned: boolean
  filePath?: string; fileName?: string; fileSize?: number; smartForm?: string
}

export async function loadClipboard(): Promise<ClipboardItem[]> {
  const d = await getDb()
  const maxItems = Math.max(10, Math.min(1000, parseInt(localStorage.getItem("app-clipboard-max-items") || "100")))
  const rows: any[] = await d.select(`SELECT * FROM clipboard_items ORDER BY timestamp DESC LIMIT ${maxItems}`)
  return rows.map(r => ({ ...r, pinned: r.pinned === 1, filePath: r.file_path, fileName: r.file_name, fileSize: r.file_size, smartForm: r.smart_form }))
}

export async function saveClipboardItem(item: ClipboardItem): Promise<void> {
  const d = await getDb()
  await d.execute(
    "INSERT OR REPLACE INTO clipboard_items (id, content, type, timestamp, pinned, file_path, file_name, file_size, smart_form) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    [item.id, item.content, item.type, item.timestamp, item.pinned ? 1 : 0, item.filePath || null, item.fileName || null, item.fileSize || null, item.smartForm || null]
  )
}

export async function deleteClipboardItem(id: string): Promise<void> {
  const d = await getDb()
  await d.execute("DELETE FROM clipboard_items WHERE id = $1", [id])
}

export async function deleteClipboardItemByContent(content: string): Promise<void> {
  const d = await getDb()
  await d.execute("DELETE FROM clipboard_items WHERE content = $1", [content])
}

export async function checkTaskExists(title: string, links: { title: string; url: string }[] | undefined): Promise<boolean> {
  const d = await getDb()
  const rows: any[] = await d.select("SELECT id, links FROM tasks WHERE title = $1 AND completed = 0", [title])
  if (rows.length === 0) return false
  if (!links || links.length === 0) return true
  for (const row of rows) {
    if (row.links) {
      try { if (JSON.stringify(JSON.parse(row.links)) === JSON.stringify(links)) return true } catch (_) {}
    }
  }
  return false
}

export async function saveAllClipboard(items: ClipboardItem[]): Promise<void> {
  const d = await getDb()
  await d.execute("DELETE FROM clipboard_items")
  for (const item of items) {
    await d.execute(
      "INSERT INTO clipboard_items (id, content, type, timestamp, pinned, file_path, file_name, file_size, smart_form) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
      [item.id, item.content, item.type, item.timestamp, item.pinned ? 1 : 0, (item as any).filePath || null, (item as any).fileName || null, (item as any).fileSize || null, (item as any).smartForm || null]
    )
  }
}

// === Snippets ===

export interface Snippet {
  id: string; title: string; content: string; category?: string; createdAt: number
}

export async function loadSnippets(): Promise<Snippet[]> {
  const d = await getDb()
  const rows: any[] = await d.select("SELECT * FROM snippets ORDER BY created_at ASC")
  return rows.map(r => ({ id: r.id, title: r.title, content: r.content, category: r.category || undefined, createdAt: r.created_at }))
}

export async function saveSnippet(s: Snippet): Promise<void> {
  const d = await getDb()
  await d.execute(
    "INSERT OR REPLACE INTO snippets (id, title, content, category, created_at) VALUES ($1, $2, $3, $4, $5)",
    [s.id, s.title, s.content, s.category || null, s.createdAt]
  )
}

export async function deleteSnippet(id: string): Promise<void> {
  const d = await getDb()
  await d.execute("DELETE FROM snippets WHERE id = $1", [id])
}

// === Export/Import ===

export async function exportAllData(): Promise<string> {
  const tasks = await loadTasks()
  const clipboardItems = await loadClipboard()
  const snippets = await loadSnippets()
  return JSON.stringify({ version: 1, exportedAt: new Date().toISOString(), tasks, clipboardItems, snippets }, null, 2)
}

export async function importAllData(json: string): Promise<void> {
  const data = JSON.parse(json)
  if (data.tasks) await saveAllTasks(data.tasks)
  if (data.clipboardItems) await saveAllClipboard(data.clipboardItems)
  if (data.snippets) {
    const d = await getDb()
    await d.execute("DELETE FROM snippets")
    for (const s of data.snippets) await saveSnippet(s)
  }
}
