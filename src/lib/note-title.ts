/** A fast local title for notes that have not been named by the user. */
export function noteTextOnly(content: string): string {
  return content.replace(/!\[[^\]\n]*\]\([^\n)]*\)/g, "").replace(/<!--nk:[0-9a-f]{8}-->/g, "").trim()
}

export function suggestNoteTitle(content: string): string {
  const lines = noteTextOnly(content).split(/\r?\n/).map(line => line
    .replace(/^\s*(?:[-*+]\s+\[[ xX]\]\s*|\d+[.)]\s+\[[ xX]\]\s*|[-*+•]\s+|\d+[.)、]\s*|[☐☑✅]\s*)/, "")
    .trim())
  const line = lines.find(value => value && !/^\d{4}[-/.年]\d{1,2}[-/.月]\d{1,2}日?$/.test(value))
    ?? lines.find(Boolean)
  if (!line) return "便签"
  const phrase = line.split(/[。！？!?；;]/, 1)[0].replace(/\s+/g, " ").trim() || line
  const characters = Array.from(phrase)
  return characters.length > 24 ? `${characters.slice(0, 24).join("")}…` : phrase
}

export function noteDisplayTitle(note: { title: string; content: string }): string {
  const title = note.title.trim()
  return title && title !== "未命名便签" ? title : suggestNoteTitle(note.content)
}
