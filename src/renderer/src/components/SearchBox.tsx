import { useEffect, useRef, useState } from 'react'
import type { SearchHit } from '@shared/types.js'
import { useStore } from '../store.js'
import { SearchIcon } from './icons.js'

/** Suche über alle Notizen. Sitzt mittig in der Registerleiste — dort, wo in Office das
 *  Suchfeld steht, und spart die eigene Titelzeile darüber. */
export function SearchBox(): React.ReactElement {
  const openPage = useStore((s) => s.openPage)

  const [query, setQuery] = useState('')
  const [results, setResults] = useState<SearchHit[]>([])
  const [open, setOpen] = useState(false)
  const searchTimer = useRef<ReturnType<typeof setTimeout> | null>(null)
  const boxRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (searchTimer.current) clearTimeout(searchTimer.current)
    const q = query.trim()
    if (!q) {
      setResults([])
      return
    }
    searchTimer.current = setTimeout(() => {
      void window.notes.search(q).then(setResults)
    }, 150)
    return () => {
      if (searchTimer.current) clearTimeout(searchTimer.current)
    }
  }, [query])

  useEffect(() => {
    const onDocClick = (e: MouseEvent): void => {
      if (boxRef.current && !boxRef.current.contains(e.target as Node)) setOpen(false)
    }
    window.addEventListener('mousedown', onDocClick)
    return () => window.removeEventListener('mousedown', onDocClick)
  }, [])

  const openHit = async (hit: SearchHit): Promise<void> => {
    setQuery('')
    setResults([])
    setOpen(false)
    await openPage(hit.file)
  }

  return (
    <div className="rb-search" ref={boxRef}>
      <SearchIcon size={14} className="rb-search-icon" />
      {/* Feste id, damit Strg+F von überall hierher springen kann. */}
      <input
        id="notes-search-input"
        type="text"
        placeholder="Notizen durchsuchen …"
        value={query}
        onChange={(e) => {
          setQuery(e.target.value)
          setOpen(true)
        }}
        onFocus={() => setOpen(true)}
      />
      {query && (
        <button
          className="rb-search-clear"
          onClick={() => {
            setQuery('')
            setResults([])
          }}
          title="Suche verwerfen"
        >
          ×
        </button>
      )}
      {open && query.trim() && (
        <div className="rb-search-results">
          {results.length === 0 && <div className="sidebar-empty small">Keine Treffer.</div>}
          {results.map((hit) => (
            <div key={hit.file} className="search-hit" onClick={() => void openHit(hit)}>
              <div className="search-hit-title">{hit.title}</div>
              <div className="search-hit-path">
                {hit.notebook} › {hit.section}
              </div>
              {hit.snippet && <div className="search-hit-snippet">{hit.snippet}</div>}
            </div>
          ))}
        </div>
      )}
    </div>
  )
}
