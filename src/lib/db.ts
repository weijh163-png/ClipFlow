import Database from "@tauri-apps/plugin-sql"
import type { Task } from "@/components/task-card"

let db: Database | null = null
let initialized = false

async function getDb(): Promise<Database> {
  if (!db) {
    db = await Database.load("sqlite:efficiency.db")
  }
  if (!initialized) {
    await db.execute(`
      CREATE TABLE IF NOT EXISTS tasks (
        id TEXT PRIMARY KEY, title TEXT NOT NULL, description TEXT,
        deadline INTEGER NOT NULL, completed INTEGER DEFAULT 0,
        category TEXT DEFAULT 'general', priority TEXT,
        created_at INTEGER NOT NULL, links TEXT, images TEXT,
        repeat_cfg TEXT, reminder_cfg TEXT
      )
    `)
    await db.execute(`
      CREATE TABLE IF NOT EXISTS clipboard_items (
        id TEXT PRIMARY KEY, content TEXT NOT NULL, type TEXT NOT NULL,
        timestamp INTEGER NOT NULL, pinned INTEGER DEFAULT 0
      )
    `)
    initialized = true
  }
  return db
}

// === Tasks ===

function serializeTask(t: Task) {
  return {
    id: t.id,
    title: t.title,
    description: t.description || "",
    deadline: t.deadline.getTime(),
    completed: t.completed ? 1 : 0,
    category: t.category,
    priority: t.priority || null,
    created_at: t.createdAt?.getTime() || Date.now(),
    links: t.links ? JSON.stringify(t.links) : null,
    images: t.images ? JSON.stringify(t.images) : null,
    repeat_cfg: t.repeat ? JSON.stringify(t.repeat) : null,
    reminder_cfg: t.reminder ? JSON.stringify(t.reminder) : null,
  }
}

function deserializeTask(row: any): Task {
  return {
    id: row.id,
    title: row.title,
    description: row.description || undefined,
    deadline: new Date(row.deadline),
    completed: row.completed === 1,
    category: row.category || "general",
    priority: row.priority || undefined,
    createdAt: new Date(row.created_at),
    links: row.links ? JSON.parse(row.links) : undefined,
    images: row.images ? JSON.parse(row.images) : undefined,
    repeat: row.repeat_cfg ? JSON.parse(row.repeat_cfg) : undefined,
    reminder: row.reminder_cfg ? JSON.parse(row.reminder_cfg) : undefined,
  }
}

export async function loadTasks(): Promise<Task[]> {
  const d = await getDb()
  const rows: any[] = await d.select("SELECT * FROM tasks ORDER BY created_at DESC")
  return rows.map(deserializeTask)
}

export async function saveTask(task: Task): Promise<void> {
  const d = await getDb()
  const s = serializeTask(task)
  await d.execute(
    `INSERT OR REPLACE INTO tasks (id, title, description, deadline, completed, category, priority, created_at, links, images, repeat_cfg, reminder_cfg)
     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)`,
    [s.id, s.title, s.description, s.deadline, s.completed, s.category, s.priority, s.created_at, s.links, s.images, s.repeat_cfg, s.reminder_cfg]
  )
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
      `INSERT OR REPLACE INTO tasks (id, title, description, deadline, completed, category, priority, created_at, links, images, repeat_cfg, reminder_cfg)
       VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)`,
      [s.id, s.title, s.description, s.deadline, s.completed, s.category, s.priority, s.created_at, s.links, s.images, s.repeat_cfg, s.reminder_cfg]
    )
  }
}

// === Clipboard ===

interface ClipboardItem {
  id: string
  content: string
  type: string
  timestamp: number
  pinned: boolean
}

export async function loadClipboard(): Promise<ClipboardItem[]> {
  const d = await getDb()
  const rows: any[] = await d.select("SELECT * FROM clipboard_items ORDER BY timestamp DESC LIMIT 200")
  return rows.map(r => ({ ...r, pinned: r.pinned === 1 }))
}

export async function saveClipboardItem(item: ClipboardItem): Promise<void> {
  const d = await getDb()
  await d.execute(
    "INSERT OR REPLACE INTO clipboard_items (id, content, type, timestamp, pinned) VALUES ($1, $2, $3, $4, $5)",
    [item.id, item.content, item.type, item.timestamp, item.pinned ? 1 : 0]
  )
}

export async function deleteClipboardItem(id: string): Promise<void> {
  const d = await getDb()
  await d.execute("DELETE FROM clipboard_items WHERE id = $1", [id])
}

export async function saveAllClipboard(items: ClipboardItem[]): Promise<void> {
  const d = await getDb()
  await d.execute("DELETE FROM clipboard_items")
  for (const item of items) {
    await d.execute(
      "INSERT INTO clipboard_items (id, content, type, timestamp, pinned) VALUES ($1, $2, $3, $4, $5)",
      [item.id, item.content, item.type, item.timestamp, item.pinned ? 1 : 0]
    )
  }
}

// === Export/Import ===

export async function exportAllData(): Promise<string> {
  const tasks = await loadTasks()
  const clipboardItems = await loadClipboard()
  const data = {
    version: 1,
    exportedAt: new Date().toISOString(),
    tasks,
    clipboardItems,
  }
  return JSON.stringify(data, null, 2)
}

export async function importAllData(json: string): Promise<void> {
  const data = JSON.parse(json)
  if (data.tasks) await saveAllTasks(data.tasks)
  if (data.clipboardItems) await saveAllClipboard(data.clipboardItems)
}
