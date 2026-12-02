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

function mb(bytes: number): string {
  return (bytes / 1024 / 1024).toFixed(bytes < 10 * 1024 * 1024 ? 1 : 0)
}

/**
 * Kleiner Hinweis auf eine neue Version, mit Fortschritt beim Laden und Installieren.
 * Selbst-Updates (AppImage/Windows) installieren sich beim Beenden ohnehin von allein — der
 * Hinweis bietet nur an, es gleich zu tun. deb/rpm installieren auf Klick (Passwortabfrage) und
 * bieten danach den Neustart an. «Später» blendet ihn für diese Version und diesen Schritt aus.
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

  // Nichts Ungespeichertes verlieren, bevor die App neu startet.
  const saveFirst = (): Promise<void> => useStore.getState().save().catch(() => undefined)

  const install = async (): Promise<void> => {
    await saveFirst()
    await window.notes.installUpdate()
  }

  const restart = async (): Promise<void> => {
    await saveFirst()
    await window.notes.restartApp()
  }

  const later = (
    <button className="ghost small" onClick={dismiss}>
      Später
    </button>
  )

  if (status.kind === 'downloading') {
    const pct = Math.max(0, Math.min(100, status.percent))
    return (
      <div className="update-banner" role="status">
        <div className="update-banner-row">
          <span>
            Version {status.version} wird geladen … <b>{Math.round(pct)} %</b>
          </span>
          {later}
        </div>
        <div className="update-progress">
          <div className="update-progress-bar" style={{ width: `${pct}%` }} />
        </div>
        <div className="update-banner-meta">
          {mb(status.transferred)} von {mb(status.total)} MB · {mb(status.bytesPerSecond)} MB/s
        </div>
      </div>
    )
  }

  if (status.kind === 'installing') {
    return (
      <div className="update-banner" role="status">
        <div className="update-banner-row">
          <span>
            {status.phase === 'auth'
              ? 'Warte auf dein Passwort …'
              : `Version ${status.version} wird installiert …`}
          </span>
        </div>
        <div className="update-progress is-indeterminate">
          <div className="update-progress-bar" />
        </div>
        <div className="update-banner-meta">
          {status.phase === 'auth'
            ? 'Das System fragt in einem eigenen Fenster nach dem Passwort.'
            : 'Du kannst währenddessen weiterarbeiten.'}
        </div>
      </div>
    )
  }

  if (status.kind === 'installed') {
    return (
      <div className="update-banner is-done" role="status">
        <div className="update-banner-row">
          <span className="update-check" aria-hidden="true">
            ✓
          </span>
          <span>Version {status.version} ist installiert. Nach einem Neustart läuft die neue Version.</span>
          <button className="small" onClick={() => void restart()}>
            Neu starten
          </button>
          {later}
        </div>
      </div>
    )
  }

  return (
    <div className="update-banner" role="status">
      <div className="update-banner-row">
        {status.kind === 'ready' && status.needsPassword ? (
          <>
            <span>Version {status.version} ist geladen. Zum Installieren fragt das System nach deinem Passwort.</span>
            <button className="small" onClick={() => void install()}>
              {status.error ? 'Nochmal versuchen' : 'Installieren'}
            </button>
          </>
        ) : status.kind === 'ready' ? (
          <>
            <span>Version {status.version} ist bereit und wird beim Beenden installiert.</span>
            <button className="small" onClick={() => void install()}>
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
        {later}
      </div>
      {status.kind === 'ready' && status.error && <div className="update-banner-error">{status.error}</div>}
    </div>
  )
}
