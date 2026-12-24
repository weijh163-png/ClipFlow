import { parseNote, serializeBlock } from "@/lib/note-markdown"
import { copyDataImage } from "@/lib/image-actions"

export async function copyNoteContent(content: string) {
  const blocks = parseNote(content)
  const images = blocks.filter(b => b.kind === "image" && b.src?.startsWith("data:image/"))
  const plain = blocks.filter(b => b.kind !== "image").map(serializeBlock).join("\n").replace(/ <!--nk:[a-f0-9]{8}-->/g, "")
  if (!images.length) return navigator.clipboard.writeText(plain)
  if (images.length === 1 && !plain.trim()) return copyDataImage(images[0].src!)
  const root = document.createElement("div")
  root.setAttribute("data-finance-note", "1")
  for (const block of blocks) {
    if (block.kind === "image" && /^data:image\/(png|jpeg);base64,/.test(block.src || "")) {
      const img = new Image()
      img.src = block.src!
      img.alt = block.alt || "图片"
      root.append(img)
    } else if (block.kind !== "image") {
      const row = document.createElement("div")
      row.textContent = serializeBlock(block).replace(/ <!--nk:[a-f0-9]{8}-->/g, "")
      root.append(row)
    }
  }
  await navigator.clipboard.write([new ClipboardItem({
    "text/html": new Blob([root.outerHTML], { type: "text/html" }),
    "text/plain": new Blob([plain], { type: "text/plain" }),
  })])
}

/** Only consume our own rows. Never insert clipboard HTML or load external images. */
export function readCopiedNote(html: string) {
  if (!html.includes("data-finance-note")) return ""
  const template = document.createElement("template")
  template.innerHTML = html
  const root = template.content.querySelector('[data-finance-note="1"]')
  if (!root) return ""
  const lines: string[] = []
  for (const node of Array.from(root.children)) {
    if (node.tagName === "DIV") lines.push(node.textContent || "")
    else if (node.tagName === "IMG") {
      const src = node.getAttribute("src") || ""
      if (!/^data:image\/(?:png|jpeg);base64,[a-zA-Z0-9+/=]+$/.test(src)) return ""
      lines.push("![图片](" + src + ")")
    }
  }
  return lines.join("\n")
}

// Keep full dimensions. PNGs and JPEGs already on the clipboard need no canvas conversion.
export async function noteImageData(file: Blob): Promise<string> {
  if (file.type === "image/png" || file.type === "image/jpeg") {
    return new Promise((resolve, reject) => {
      const reader = new FileReader()
      reader.onload = () => resolve(String(reader.result))
      reader.onerror = () => reject(new Error("读取图片失败"))
      reader.readAsDataURL(file)
    })
  }
  const bitmap = await createImageBitmap(file)
  try {
    const canvas = document.createElement("canvas")
    canvas.width = bitmap.width
    canvas.height = bitmap.height
    const ctx = canvas.getContext("2d")
    if (!ctx) throw new Error("无法读取图片")
    ctx.drawImage(bitmap, 0, 0)
    const src = canvas.toDataURL("image/png")
    if (!src.startsWith("data:image/")) throw new Error("图片太大，无法插入")
    return src
  } finally { bitmap.close() }
}
