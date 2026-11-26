/** Die Fehlermeldung ohne Electrons „Error invoking remote method …"-Vorspann. */
export function cleanError(err: unknown): string {
  const text = err instanceof Error ? err.message : String(err)
  return text.replace(/^Error invoking remote method '[^']*': (Error: )?/, '')
}
