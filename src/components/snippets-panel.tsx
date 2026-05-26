import { useState, useEffect, useCallback } from "react"
import { motion, AnimatePresence } from "framer-motion"
import { invoke } from "@tauri-apps/api/core"
import { loadSnippets, saveSnippet, deleteSnippet, type Snippet } from "@/lib/db"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog"

// ─── 纯文本微徽章卡片，不引入任何图标 ────────────────

export function SnippetsPanel() {
  const [snippets, setSnippets] = useState<Snippet[]>([])
  const [search, setSearch] = useState("")
  const [addOpen, setAddOpen] = useState(false)
  const [editItem, setEditItem] = useState<Snippet | null>(null)
  const [title, setTitle] = useState("")
  const [content, setContent] = useState("")
  const [category, setCategory] = useState("")

  useEffect(() => { loadSnippets().then(setSnippets) }, [])

  const categories = [...new Set(snippets.map(s => s.category).filter(Boolean))] as string[]
  const [activeCategory, setActiveCategory] = useState<string>("")

  const filtered = snippets.filter(s => {
    if (search && !s.title.includes(search) && !s.content.includes(search)) return false
    if (activeCategory && s.category !== activeCategory) return false
    return true
  })

  const handlePaste = useCallback(async (s: Snippet) => {
    await invoke("paste_snippet", { content: s.content })
  }, [])

  const handleSave = async () => {
    if (!title.trim() || !content.trim()) return
    const s: Snippet = {
      id: editItem?.id || Date.now().toString(),
      title: title.trim(),
      content: content.trim(),
      category: category.trim() || undefined,
      createdAt: editItem?.createdAt || Date.now(),
    }
    await saveSnippet(s)
    setSnippets(prev => {
      const idx = prev.findIndex(p => p.id === s.id)
      return idx >= 0 ? prev.map(p => p.id === s.id ? s : p) : [s, ...prev]
    })
    setAddOpen(false); setEditItem(null); setTitle(""); setContent(""); setCategory("")
  }

  const handleDelete = async (id: string) => {
    await deleteSnippet(id)
    setSnippets(prev => prev.filter(s => s.id !== id))
  }

  const openEdit = (s: Snippet) => {
    setEditItem(s); setTitle(s.title); setContent(s.content); setCategory(s.category || "")
    setAddOpen(true)
  }

  return (
    <div className="flex h-full flex-col">
      {/* 搜索 + 新增 */}
      <div className="mb-2 flex gap-1.5">
        <Input placeholder="搜索短语..." value={search} onChange={e => setSearch(e.target.value)}
          className="flex-1 bg-secondary/50 border-0 focus-visible:ring-1 h-7 text-xs" />
        <Button variant="outline" size="sm" className="h-7 text-xs px-2 shrink-0"
          onClick={() => { setEditItem(null); setTitle(""); setContent(""); setCategory(""); setAddOpen(true) }}>
          +新增
        </Button>
      </div>

      {/* 分类徽章 */}
      {categories.length > 0 && (
        <div className="flex gap-1 mb-2 flex-wrap">
          <button onClick={() => setActiveCategory("")}
            className={`text-[11px] px-2 py-0.5 rounded-full transition-colors ${!activeCategory ? "bg-primary/15 text-primary" : "text-muted-foreground hover:text-foreground"}`}>
            全部
          </button>
          {categories.map(c => (
            <button key={c} onClick={() => setActiveCategory(c === activeCategory ? "" : c)}
              className={`text-[11px] px-2 py-0.5 rounded-full transition-colors ${activeCategory === c ? "bg-primary/15 text-primary" : "text-muted-foreground hover:text-foreground"}`}>
              {c}
            </button>
          ))}
        </div>
      )}

      {/* 短语列表 */}
      <div className="flex-1 w-full overflow-y-auto min-h-0 -mx-1 px-1">
        <AnimatePresence mode="popLayout">
          {filtered.map(s => (
            <motion.div key={s.id} initial={{ opacity: 0, y: 8 }} animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.95 }} transition={{ duration: 0.15 }} className="mb-2">
              <div className="group relative rounded-xl p-2.5 bg-card hover:bg-secondary/50 border border-transparent hover:border-border transition-all cursor-pointer"
                onClick={() => handlePaste(s)}>
                <div className="flex items-center justify-between mb-1">
                  <div className="flex items-center gap-1.5 min-w-0">
                    <span className="text-sm font-medium truncate">{s.title}</span>
                    {s.category && <span className="text-[10px] text-muted-foreground/60 shrink-0">{s.category}</span>}
                  </div>
                  <div className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 transition-opacity shrink-0">
                    <button className="text-[10px] text-muted-foreground hover:text-foreground px-1"
                      onClick={e => { e.stopPropagation(); openEdit(s) }}>
                      编辑
                    </button>
                    <button className="text-[10px] text-destructive/60 hover:text-destructive px-1"
                      onClick={e => { e.stopPropagation(); handleDelete(s.id) }}>
                      删除
                    </button>
                  </div>
                </div>
                <p className="text-xs leading-relaxed line-clamp-2 text-foreground/70">{s.content}</p>
              </div>
            </motion.div>
          ))}
        </AnimatePresence>
        {filtered.length === 0 && (
          <div className="flex flex-col items-center justify-center py-12 text-muted-foreground">
            <p className="text-sm">暂无快捷短语</p>
            <p className="text-[11px] mt-1">点击"+新增"创建常用话术，点击卡片一键上屏</p>
          </div>
        )}
      </div>

      {/* 新增/编辑弹窗 */}
      <Dialog open={addOpen} onOpenChange={setAddOpen}>
        <DialogContent className="max-w-sm">
          <DialogHeader><DialogTitle className="text-base">{editItem ? "编辑短语" : "新增快捷短语"}</DialogTitle></DialogHeader>
          <div className="space-y-3">
            <div>
              <label className="text-xs font-medium">标题</label>
              <Input value={title} onChange={e => setTitle(e.target.value)} placeholder="例如：银行回单已上传"
                className="mt-1 h-8 text-sm" />
            </div>
            <div>
              <label className="text-xs font-medium">内容（点击卡片后粘贴的内容）</label>
              <textarea value={content} onChange={e => setContent(e.target.value)}
                placeholder="例如：您好，本月银行回单已上传至共享盘，请查收核对。"
                className="mt-1 w-full bg-secondary/30 rounded-lg p-2 text-sm resize-none h-24 border border-border/50 focus:outline-none focus:ring-1 focus:ring-primary/50" />
            </div>
            <div>
              <label className="text-xs font-medium">分类（可选）</label>
              <Input value={category} onChange={e => setCategory(e.target.value)} placeholder="如：银行 / 税务 / 通用"
                className="mt-1 h-8 text-sm" />
            </div>
          </div>
          <div className="flex justify-end gap-2 pt-2">
            <Button variant="outline" size="sm" onClick={() => setAddOpen(false)}>取消</Button>
            <Button size="sm" onClick={handleSave} disabled={!title.trim() || !content.trim()}>保存</Button>
          </div>
        </DialogContent>
      </Dialog>
    </div>
  )
}
