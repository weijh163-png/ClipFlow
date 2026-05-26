import React, { useState, useRef } from 'react'

interface ShortcutInputProps {
  value: string
  onChange: (newValue: string) => void
}

export function ShortcutInput({ value, onChange }: ShortcutInputProps) {
  const [isRecording, setIsRecording] = useState(false)
  const buttonRef = useRef<HTMLButtonElement>(null)

  const handleKeyDown = (e: React.KeyboardEvent) => {
    e.preventDefault()
    e.stopPropagation()

    const keys: string[] = []
    if (e.ctrlKey) keys.push('Ctrl')
    if (e.altKey) keys.push('Alt')
    if (e.shiftKey) keys.push('Shift')
    if (e.metaKey) keys.push('Command')

    const forbiddenKeys = ['Control', 'Alt', 'Shift', 'Meta']

    if (!forbiddenKeys.includes(e.key)) {
      if (e.key === ' ') keys.push('Space')
      else if (e.key.length === 1) keys.push(e.key.toUpperCase())
      else keys.push(e.key)
    }

    if (keys.length > 0 && !forbiddenKeys.includes(e.key)) {
      onChange(keys.join('+'))
      setIsRecording(false)
      buttonRef.current?.blur()
    }
  }

  return (
    <button
      ref={buttonRef}
      onFocus={() => setIsRecording(true)}
      onBlur={() => setIsRecording(false)}
      onKeyDown={handleKeyDown}
      className={`px-2 py-0.5 rounded text-[10px] font-mono transition-all outline-none border min-w-[110px] text-right ${
        isRecording
          ? 'bg-primary/10 border-primary/50 text-primary'
          : 'bg-secondary/50 border-border/50 text-muted-foreground hover:bg-secondary'
      }`}
    >
      {isRecording ? '按下组合键...' : value || '未绑定'}
    </button>
  )
}
