import { useEffect } from "react"

interface UseSmartHideOptions {
  enabled: boolean
  delayMinutes: number
  onIdle: () => void
}

export function useSmartHide(options: UseSmartHideOptions) {
  const { enabled, delayMinutes, onIdle } = options

  useEffect(() => {
    if (!enabled) return
    let timer: ReturnType<typeof setTimeout>

    const resetTimer = () => {
      clearTimeout(timer)
      if (!document.hidden) timer = setTimeout(onIdle, delayMinutes * 60000)
    }

    window.addEventListener('keydown', resetTimer)
    window.addEventListener('mousedown', resetTimer)
    window.addEventListener('mousemove', resetTimer)
    window.addEventListener('focus', resetTimer)
    document.addEventListener('visibilitychange', resetTimer)
    resetTimer()

    return () => {
      window.removeEventListener('keydown', resetTimer)
      window.removeEventListener('mousedown', resetTimer)
      window.removeEventListener('mousemove', resetTimer)
      window.removeEventListener('focus', resetTimer)
      document.removeEventListener('visibilitychange', resetTimer)
      clearTimeout(timer)
    }
  }, [enabled, delayMinutes, onIdle])
}
