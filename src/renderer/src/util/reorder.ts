/**
 * Verschiebt `path` an die Stelle von `targetPath` in `paths` und schreibt die neue Reihenfolge
 * als Basisnamen (so speichert setOrder sie: siehe vault.ts `orderBy`). `containerPath` ist der
 * Ordner, dessen .notebook.json/.section.json/vault.json die Reihenfolge trägt — '' für die
 * Notizbücher selbst (Vault-Wurzel).
 */
export async function reorder(
  containerPath: string,
  paths: string[],
  fromPath: string,
  targetPath: string
): Promise<void> {
  if (fromPath === targetPath) return
  const from = paths.indexOf(fromPath)
  const to = paths.indexOf(targetPath)
  if (from < 0 || to < 0) return
  const next = [...paths]
  const [moved] = next.splice(from, 1)
  next.splice(to, 0, moved)
  await window.notes.setOrder(
    containerPath,
    next.map((p) => p.split('/').pop() as string)
  )
}
