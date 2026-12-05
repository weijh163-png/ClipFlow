import Database from "@tauri-apps/plugin-sql"
import type { Task } from "@/components/task-card"
import { suggestClipboardTask, clipboardTaskKey, type ClipboardTaskSource } from "@/lib/clipboard-task"
import { emit } from "@tauri-apps/api/event"
import { listNotes } from "@/lib/notes"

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
        deadline INTEGER, completed INTEGER DEFAULT 0,
        category TEXT DEFAULT 'general', priority TEXT,
        created_at INTEGER NOT NULL, links TEXT, images TEXT,
        repeat_cfg TEXT, reminder_cfg TEXT,
        is_important INTEGER DEFAULT 0, is_urgent INTEGER DEFAULT 0,
        is_tax_task INTEGER DEFAULT 0, tax_id TEXT,
        source_key TEXT, deadline_date_only INTEGER DEFAULT 0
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

    if (currentVersion < 3) {
      // Keep the old table as a recoverable backup until the nullable copy is installed.
      const info: any[] = await db.select("PRAGMA table_info(tasks)")
      if (info.find(c => c.name === "deadline")?.notnull === 1) {
        const oldTable: any[] = await db.select("SELECT name FROM sqlite_master WHERE type='table' AND name='tasks_backup_20261012'")
        if (oldTable.length) {
          const remaining: any[] = await db.select("SELECT COUNT(*) AS n FROM tasks")
          if (remaining[0].n !== 0) throw new Error("Task migration recovery needs manual inspection")
        }
        await db.execute(`CREATE TABLE IF NOT EXISTS tasks_nullable_20261012 (
          id TEXT PRIMARY KEY, title TEXT NOT NULL, description TEXT, deadline INTEGER,
          completed INTEGER DEFAULT 0, category TEXT DEFAULT 'general', priority TEXT,
          created_at INTEGER NOT NULL, links TEXT, images TEXT, repeat_cfg TEXT,
          reminder_cfg TEXT, is_important INTEGER DEFAULT 0, is_urgent INTEGER DEFAULT 0,
          is_tax_task INTEGER DEFAULT 0, tax_id TEXT, source_key TEXT)`)
        await db.execute(`INSERT OR REPLACE INTO tasks_nullable_20261012
          (id,title,description,deadline,completed,category,priority,created_at,links,images,repeat_cfg,reminder_cfg,is_important,is_urgent,is_tax_task,tax_id)
          SELECT id,title,description,deadline,completed,category,priority,created_at,links,images,repeat_cfg,reminder_cfg,is_important,is_urgent,is_tax_task,tax_id FROM ${oldTable.length ? "tasks_backup_20261012" : "tasks"}`)
        const counts: any[] = await db.select(`SELECT (SELECT COUNT(*) FROM ${oldTable.length ? "tasks_backup_20261012" : "tasks"}) old_count, (SELECT COUNT(*) FROM tasks_nullable_20261012) new_count`)
        if (counts[0].old_count !== counts[0].new_count) throw new Error("Task migration copy incomplete")
        if (oldTable.length) await db.execute("DROP TABLE tasks")
        else await db.execute("ALTER TABLE tasks RENAME TO tasks_backup_20261012")
        await db.execute("ALTER TABLE tasks_nullable_20261012 RENAME TO tasks")
      } else {
        const cols: any[] = await db.select("PRAGMA table_info(tasks)")
        if (!cols.some(c => c.name === "source_key")) await db.execute("ALTER TABLE tasks ADD COLUMN source_key TEXT")
      }
      await db.execute("CREATE UNIQUE INDEX IF NOT EXISTS idx_tasks_source_open ON tasks(source_key) WHERE source_key IS NOT NULL AND completed = 0")
      await db.execute("INSERT OR REPLACE INTO _migrations (version) VALUES (3)")
    }
    if (currentVersion < 4) {
      const cols: any[] = await db.select("PRAGMA table_info(tasks)")
      if (!cols.some(c => c.name === "deadline_date_only")) await db.execute("ALTER TABLE tasks ADD COLUMN deadline_date_only INTEGER DEFAULT 0")
      await db.execute("INSERT OR REPLACE INTO _migrations (version) VALUES (4)")
    }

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
    deadline: t.deadline?.getTime() ?? null, deadline_date_only: t.deadlineDateOnly ? 1 : 0, completed: t.completed ? 1 : 0,
    category: t.category, priority: t.priority || null,
    created_at: t.createdAt?.getTime() || Date.now(),
    links: t.links ? JSON.stringify(t.links) : null,
    images: t.images ? JSON.stringify(t.images) : null,
    repeat_cfg: t.repeat ? JSON.stringify(t.repeat) : null,
    reminder_cfg: t.reminder ? JSON.stringify(t.reminder) : null,
    is_important: t.isImportant ? 1 : 0, is_urgent: t.isUrgent ? 1 : 0,
    is_tax_task: t.isTaxTask ? 1 : 0, tax_id: t.taxId || null, source_key: t.sourceKey || null,
  }
}

function deserializeTask(row: any): Task {
  return {
    id: row.id, title: row.title, description: row.description || undefined,
    deadline: row.deadline == null ? null : new Date(row.deadline), deadlineDateOnly: row.deadline_date_only === 1, completed: row.completed === 1,
    category: row.category || "general", priority: row.priority || undefined,
    createdAt: new Date(row.created_at),
    links: row.links ? JSON.parse(row.links) : undefined,
    images: row.images ? JSON.parse(row.images) : undefined,
    repeat: row.repeat_cfg ? JSON.parse(row.repeat_cfg) : undefined,
    reminder: row.reminder_cfg ? (() => { const value = JSON.parse(row.reminder_cfg); return { ...value, time: new Date(value.time) } })() : undefined,
    isImportant: row.is_important === 1, isUrgent: row.is_urgent === 1,
    isTaxTask: row.is_tax_task === 1, taxId: row.tax_id || undefined, sourceKey: row.source_key || undefined,
  }
}

export async function loadTasks(): Promise<Task[]> {
  const d = await getDb()
  const rows: any[] = await d.select("SELECT * FROM tasks ORDER BY created_at DESC")
  return rows.map(deserializeTask)
}

export async function loadOpenTaskSourceKeys(): Promise<Set<string>> {
  const d = await getDb()
  const rows: { source_key: string }[] = await d.select("SELECT source_key FROM tasks WHERE source_key IS NOT NULL AND completed = 0")
  return new Set(rows.map(r => r.source_key))
}

export async function findOpenTaskForClipboard(source: ClipboardTaskSource): Promise<Task | null> {
  const d = await getDb()
  const key = await clipboardTaskKey(source)
  const rows: any[] = await d.select("SELECT * FROM tasks WHERE source_key = $1 AND completed = 0 LIMIT 1", [key])
  return rows.length ? deserializeTask(rows[0]) : null
}

export async function saveTask(task: Task): Promise<void> {
  const d = await getDb(); const s = serializeTask(task)
  await d.execute(
    `INSERT INTO tasks (id, title, description, deadline, completed, category, priority, created_at, links, images, repeat_cfg, reminder_cfg, is_important, is_urgent, is_tax_task, tax_id, source_key, deadline_date_only)
     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18)
     ON CONFLICT(id) DO UPDATE SET title=excluded.title, description=excluded.description, deadline=excluded.deadline,
     completed=excluded.completed, category=excluded.category, priority=excluded.priority, links=excluded.links,
     images=excluded.images, repeat_cfg=excluded.repeat_cfg, reminder_cfg=excluded.reminder_cfg,
     is_important=excluded.is_important, is_urgent=excluded.is_urgent, is_tax_task=excluded.is_tax_task,
     tax_id=excluded.tax_id, source_key=excluded.source_key, deadline_date_only=excluded.deadline_date_only`,
    [s.id, s.title, s.description, s.deadline, s.completed, s.category, s.priority, s.created_at, s.links, s.images, s.repeat_cfg, s.reminder_cfg, s.is_important, s.is_urgent, s.is_tax_task, s.tax_id, s.source_key, s.deadline_date_only]
  )
  await emit("tasks-changed")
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
  await emit("tasks-changed")
}

export async function deleteCompletedTasksFromDb(ids: string[]): Promise<void> {
  if (!ids.length) return
  const d = await getDb()
  for (let offset = 0; offset < ids.length; offset += 500) {
    const batch = ids.slice(offset, offset + 500)
    const placeholders = batch.map((_, index) => `$${index + 1}`).join(", ")
    await d.execute(
      `INSERT OR IGNORE INTO deleted_tax_log (tax_id)
       SELECT tax_id FROM tasks WHERE completed = 1 AND is_tax_task = 1 AND tax_id IS NOT NULL AND id IN (${placeholders})`,
      batch,
    )
    await d.execute(`DELETE FROM tasks WHERE completed = 1 AND id IN (${placeholders})`, batch)
  }
  await emit("tasks-changed")
}

export async function createTaskFromClipboard(source: ClipboardTaskSource, overrides: { title?: string; deadline?: Date | null; dateOnly?: boolean; links?: { title: string; url: string }[]; allowDuplicate?: boolean } = {}): Promise<{ task: Task; created: boolean }> {
  const d = await getDb()
  const suggestion = suggestClipboardTask(source)
  const key = await clipboardTaskKey(source)
  const id = crypto.randomUUID()
  const task: Task = {
    id, title: (overrides.title ?? suggestion.title).trim() || suggestion.title,
    description: source.type === "file" ? `来源文件：${source.filePath || source.content}` : source.content,
    deadline: overrides.deadline === undefined ? suggestion.deadline : overrides.deadline,
    deadlineDateOnly: overrides.dateOnly ?? (overrides.deadline === undefined && suggestion.dateOnly),
    completed: false, category: "work", createdAt: new Date(),
    links: overrides.links ?? suggestion.links, sourceKey: overrides.allowDuplicate ? undefined : key,
  }
  const s = serializeTask(task)
  await d.execute(`INSERT OR IGNORE INTO tasks (id,title,description,deadline,completed,category,priority,created_at,links,images,repeat_cfg,reminder_cfg,is_important,is_urgent,is_tax_task,tax_id,source_key,deadline_date_only)
    VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18)`,
    [s.id,s.title,s.description,s.deadline,s.completed,s.category,s.priority,s.created_at,s.links,s.images,s.repeat_cfg,s.reminder_cfg,s.is_important,s.is_urgent,s.is_tax_task,s.tax_id,s.source_key,s.deadline_date_only])
  const rows: any[] = overrides.allowDuplicate
    ? await d.select("SELECT * FROM tasks WHERE id = $1", [id])
    : await d.select("SELECT * FROM tasks WHERE source_key = $1 AND completed = 0 LIMIT 1", [key])
  if (!rows.length) throw new Error("创建待办后未能读回")
  await emit("tasks-changed")
  return { task: deserializeTask(rows[0]), created: rows[0].id === id }
}

export async function saveAllTasks(tasks: Task[]): Promise<void> {
  const d = await getDb()
  await d.execute("DELETE FROM tasks")
  for (const t of tasks) {
    const s = serializeTask(t)
    await d.execute(
      `INSERT INTO tasks (id, title, description, deadline, completed, category, priority, created_at, links, images, repeat_cfg, reminder_cfg, is_important, is_urgent, is_tax_task, tax_id, source_key, deadline_date_only)
       VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18)`,
      [s.id, s.title, s.description, s.deadline, s.completed, s.category, s.priority, s.created_at, s.links, s.images, s.repeat_cfg, s.reminder_cfg, s.is_important, s.is_urgent, s.is_tax_task, s.tax_id, s.source_key, s.deadline_date_only]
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

export async function loadClipboardIds(): Promise<string[]> {
  const d = await getDb()
  const rows: { id: string }[] = await d.select("SELECT id FROM clipboard_items")
  return rows.map(row => row.id)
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

export async function deleteClipboardItems(ids: string[]): Promise<void> {
  const d = await getDb()
  for (let start = 0; start < ids.length; start += 400) {
    const chunk = ids.slice(start, start + 400)
    await d.execute(`DELETE FROM clipboard_items WHERE id IN (${chunk.map(() => "?").join(",")})`, chunk)
  }
}

export async function toggleClipboardPins(ids: string[]): Promise<void> {
  const d = await getDb()
  for (let start = 0; start < ids.length; start += 400) {
    const chunk = ids.slice(start, start + 400)
    await d.execute(`UPDATE clipboard_items SET pinned = 1 - pinned WHERE id IN (${chunk.map(() => "?").join(",")})`, chunk)
  }
}

export async function clearClipboardHistory(): Promise<void> {
  const d = await getDb()
  await d.execute("DELETE FROM clipboard_items")
}

export async function deleteClipboardItemByContent(content: string): Promise<void> {
  const d = await getDb()
  await d.execute("DELETE FROM clipboard_items WHERE content = $1", [content])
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
  const notes = await listNotes()
  return JSON.stringify({ version: 2, exportedAt: new Date().toISOString(), tasks, clipboardItems, snippets, notes }, null, 2)
}

export async function importAllData(json: string): Promise<void> {
  const data = JSON.parse(json)
  if (data.notes != null && !Array.isArray(data.notes)) throw new Error("便签备份格式不正确")
  if (data.snippets != null && !Array.isArray(data.snippets)) throw new Error("旧短语备份格式不正确")
  if (Array.isArray(data.notes)) await listNotes() // Mark legacy migration before importing the backup's old snippets.
  if (data.tasks) await saveAllTasks(data.tasks.map((task: any) => ({
    ...task,
    deadline: task.deadline ? new Date(task.deadline) : null,
    createdAt: task.createdAt ? new Date(task.createdAt) : new Date(),
    reminder: task.reminder?.time ? { ...task.reminder, time: new Date(task.reminder.time) } : task.reminder,
  })))
  if (data.clipboardItems) await saveAllClipboard(data.clipboardItems)
  if (data.snippets) {
    const d = await getDb()
    await d.execute("DELETE FROM snippets")
    for (const s of data.snippets) await saveSnippet(s)
  }
  if (data.notes || data.snippets) {
    await listNotes() // Rust initializes the new table and runs the one-time migration.
    const d = await getDb()
    const source = Array.isArray(data.notes) ? data.notes : data.snippets
    for (const n of source) {
      if (!n || typeof n.id !== "string" || !/^[A-Za-z0-9_-]{1,64}$/.test(n.id) || typeof n.content !== "string") continue
      await d.execute(`INSERT OR ${Array.isArray(data.notes) ? "REPLACE" : "IGNORE"} INTO sticky_notes
        (id,title,content,category,created_at,updated_at,pinned,auto_hide,detached,x,y,width,height,color,opacity)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,0,$9,$10,$11,$12,$13,$14)`, [
        n.id, typeof n.title === "string" ? n.title : "未命名便签", n.content,
        typeof n.category === "string" ? n.category : null,
        Number(n.created_at ?? n.createdAt) || Date.now(), Number(n.updated_at) || Number(n.created_at ?? n.createdAt) || Date.now(),
        n.pinned ? 1 : 0, n.auto_hide ? 1 : 0,
        Number.isFinite(n.x) ? n.x : null, Number.isFinite(n.y) ? n.y : null,
        Number.isFinite(n.width) ? n.width : null, Number.isFinite(n.height) ? n.height : null,
        ["yellow", "pink", "blue", "green", "purple"].includes(n.color) ? n.color : "yellow",
        Number.isFinite(n.opacity) && n.opacity >= 0.4 && n.opacity <= 1 ? n.opacity : 1,
      ])
    }
    await emit("notes-changed", "*")
  }
  await emit("tasks-changed")
  await emit("clipboard-recorded")
}
