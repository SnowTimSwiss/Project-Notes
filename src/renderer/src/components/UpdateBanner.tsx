import { useEffect, useState } from 'react'
import type { UpdateStatus } from '@shared/types.js'
import { useStore } from '../store.js'

const DISMISSED = 'ui-update-dismissed'

function dismissedVersion(): string | null {
  try {
    return localStorage.getItem(DISMISSED)
  } catch {
    return null
  }
}

/**
 * Kleiner Hinweis auf eine neue Version. Selbst-Updates (AppImage/Windows) installieren sich beim
 * Beenden ohnehin von allein — der Hinweis bietet nur an, es gleich zu tun. «Später» blendet ihn
 * für diese Version aus.
 */
export function UpdateBanner(): React.ReactElement | null {
  const [status, setStatus] = useState<UpdateStatus | null>(null)
  const [hidden, setHidden] = useState<string | null>(dismissedVersion)

  useEffect(() => window.notes.onUpdateStatus(setStatus), [])

  if (!status || hidden === `${status.kind}:${status.version}`) return null

  const dismiss = (): void => {
    const key = `${status.kind}:${status.version}`
    setHidden(key)
    try {
      localStorage.setItem(DISMISSED, key)
    } catch {
      // ohne Speicher erscheint der Hinweis beim nächsten Start einfach wieder
    }
  }

  const restart = async (): Promise<void> => {
    // Nichts Ungespeichertes verlieren.
    await useStore.getState().save().catch(() => undefined)
    await window.notes.installUpdate()
  }

  return (
    <div className="update-banner" role="status">
      {status.kind === 'ready' && status.needsPassword ? (
        <>
          <span>Version {status.version} ist geladen. Zum Installieren fragt das System nach deinem Passwort.</span>
          <button className="small" onClick={() => void restart()}>
            Installieren und neu starten
          </button>
        </>
      ) : status.kind === 'ready' ? (
        <>
          <span>Version {status.version} ist bereit und wird beim Beenden installiert.</span>
          <button className="small" onClick={() => void restart()}>
            Jetzt neu starten
          </button>
        </>
      ) : status.how === 'flatpak' ? (
        <>
          <span>Version {status.version} ist erschienen und kommt mit der nächsten Software-Aktualisierung.</span>
          <button className="ghost small" onClick={() => void window.notes.openUpdate()}>
            Was ist neu?
          </button>
        </>
      ) : (
        <>
          <span>Version {status.version} ist verfügbar.</span>
          <button className="small" onClick={() => void window.notes.openUpdate()}>
            Herunterladen
          </button>
        </>
      )}
      <button className="ghost small" onClick={dismiss}>
        Später
      </button>
    </div>
  )
}
