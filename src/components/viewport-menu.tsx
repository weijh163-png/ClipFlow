import { useLayoutEffect, useRef, type ComponentProps, type RefObject } from "react"
import { createPortal } from "react-dom"
import { clampNoteMenu } from "@/lib/note-menu"

export function ViewportMenu({ x, y, menuRef, style, ...props }: ComponentProps<"div"> & {
  x: number
  y: number
  menuRef?: RefObject<HTMLDivElement | null>
}) {
  const local = useRef<HTMLDivElement>(null)
  const ref = menuRef ?? local
  useLayoutEffect(() => {
    const element = ref.current
    if (!element) return
    const place = () => {
      const w = document.documentElement.clientWidth
      const h = document.documentElement.clientHeight
      element.style.maxWidth = Math.max(0, w - 8) + "px"
      element.style.maxHeight = Math.max(0, h - 8) + "px"
      const rect = element.getBoundingClientRect()
      const at = clampNoteMenu(x, y, rect.width, rect.height, w, h)
      element.style.left = at.x + "px"
      element.style.top = at.y + "px"
    }
    place()
    const observer = new ResizeObserver(place)
    observer.observe(element)
    window.addEventListener("resize", place)
    return () => { observer.disconnect(); window.removeEventListener("resize", place) }
  }, [x, y, ref])
  return createPortal(<div {...props} ref={ref} style={{ ...style, position: "fixed", zIndex: 10000,
    boxSizing: "border-box", minWidth: 0, overflowY: "auto", overflowX: "hidden", overscrollBehavior: "contain",
    overflowWrap: "anywhere" }}/>, document.body)
}
