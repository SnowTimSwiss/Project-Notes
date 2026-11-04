export type Theme = 'light' | 'dark'

const STORAGE_KEY = 'ui-theme'

/** Beim ersten Start entscheidet das System, danach die bewusst gewählte Darstellung. */
export function resolveTheme(): Theme {
  const saved = localStorage.getItem(STORAGE_KEY)
  if (saved === 'light' || saved === 'dark') return saved
  return window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'
}

/** Vor dem ersten Render aufrufen, damit die App nicht kurz hell aufblitzt. */
export function applyTheme(theme: Theme): void {
  document.documentElement.dataset.theme = theme
  document.documentElement.style.colorScheme = theme
}

export function rememberTheme(theme: Theme): void {
  localStorage.setItem(STORAGE_KEY, theme)
}
