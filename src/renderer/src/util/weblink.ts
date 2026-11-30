/**
 * Macht aus einer Eingabe eine Webadresse, falls sie wie eine aussieht: „https://…“, „www.…“
 * oder „domain.tld/pfad“. Leerzeichen schliessen es aus — ein Satz ist keine Adresse.
 */
export function normalizeUrl(input: string): string | null {
  const text = input.trim()
  if (!text || /\s/.test(text)) return null
  if (/^https?:\/\/[^\s/.]+\.[^\s]+$/i.test(text) || /^https?:\/\/localhost(:\d+)?(\/\S*)?$/i.test(text)) return text
  if (/^www\.[^\s/.]+\.[^\s]+$/i.test(text)) return `https://${text}`
  if (/^[a-z0-9-]+(\.[a-z0-9-]+)*\.[a-z]{2,}(:\d+)?(\/\S*)?$/i.test(text)) return `https://${text}`
  return null
}

export function isWebHref(href: string | null | undefined): href is string {
  return !!href && /^(https?:|mailto:)/i.test(href)
}
