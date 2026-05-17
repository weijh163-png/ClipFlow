import { useEffect, useRef } from "react"

interface UseSmartHideOptions {
  enabled: boolean
  delayMinutes: number
  onIdle?: () => void
  onActive?: () => void
}

export function useSmartHide(options: UseSmartHideOptions) {
  const { enabled, delayMinutes, onIdle, onActive } = options
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const hiddenRef = useRef(false)

  useEffect(() => {
    if (!enabled) {
      if (timerRef.current) { clearTimeout(timerRef.current); timerRef.current = null }
      if (hiddenRef.current) { hiddenRef.current = false; onActive?.() }
      return
    }

    const resetTimer = () => {
      if (timerRef.current) clearTimeout(timerRef.current)
      if (hiddenRef.current) { hiddenRef.current = false; onActive?.() }
      timerRef.current = setTimeout(() => { hiddenRef.current = true; onIdle?.() }, delayMinutes * 60000)
    }

    window.addEventListener('keydown', resetTimer)
    window.addEventListener('mousedown', resetTimer)
    window.addEventListener('mousemove', resetTimer)
    resetTimer()

    return () => {
      window.removeEventListener('keydown', resetTimer)
      window.removeEventListener('mousedown', resetTimer)
      window.removeEventListener('mousemove', resetTimer)
      if (timerRef.current) clearTimeout(timerRef.current)
    }
  }, [enabled, delayMinutes, onIdle, onActive])
}
