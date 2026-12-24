import { invoke } from "@tauri-apps/api/core"

export function viewOriginal(source: { id: string } | { data: string }) {
  return invoke<void>("image_viewer_open", source)
}

export async function copyHistoryImage(id: string, paste = false) {
  await invoke("clipboard_copy_image", { id })
  if (paste) await invoke("paste_snippet", { content: "" })
}

export async function asPng(data: string): Promise<Blob> {
  if (!/^data:image\/(png|jpeg);base64,/.test(data)) throw new Error("无法读取图片")
  const src = await (await fetch(data)).blob()
  if (src.type === "image/png") return src
  const bitmap = await createImageBitmap(src)
  try {
    const canvas = document.createElement("canvas")
    canvas.width = bitmap.width
    canvas.height = bitmap.height
    const ctx = canvas.getContext("2d")
    if (!ctx) throw new Error("无法读取图片")
    ctx.drawImage(bitmap, 0, 0)
    return await new Promise<Blob>((resolve, reject) => canvas.toBlob(result =>
      result ? resolve(result) : reject(new Error("图片转换失败")), "image/png"))
  } finally { bitmap.close() }
}

export async function copyDataImage(src: string) {
  const png = await asPng(src)
  await navigator.clipboard.write([new ClipboardItem({ "image/png": png })])
}
