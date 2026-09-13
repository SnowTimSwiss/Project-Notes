import { useState } from 'react'

/** Kleines Umbenennen-Feld, das sich per Enter/Escape/Blur wieder schließt. */
export function InlineRename({
  initial,
  onDone
}: {
  initial: string
  onDone: (name: string | null) => void
}): React.ReactElement {
  const [value, setValue] = useState(initial)
  return (
    <input
      className="rename-input"
      autoFocus
      value={value}
      onChange={(e) => setValue(e.target.value)}
      onBlur={() => onDone(value.trim() || null)}
      onKeyDown={(e) => {
        if (e.key === 'Enter') onDone(value.trim() || null)
        if (e.key === 'Escape') onDone(null)
      }}
      onFocus={(e) => e.target.select()}
      onPointerDown={(e) => e.stopPropagation()}
    />
  )
}
