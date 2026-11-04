/**
 * LaTeX → lesbarer Unicode-Text.
 *
 * Modelle schreiben Mathematik als `$\mathbb{N}$`, egal wie man sie bittet — und ein Chat, in dem
 * das roh dasteht, ist unlesbar. Ein richtiger Formelsatz (KaTeX) wäre ein weiteres Paket und
 * eine weitere Sanitizer-Frage; für das, was in Notizen vorkommt — Mengen, Operatoren, kleine
 * Indizes —, reicht das Ersetzen durch die Zeichen, die Unicode ohnehin hat.
 *
 * Was sich nicht übersetzen lässt, verliert nur seinen Backslash und bleibt lesbar.
 */

const BLACKBOARD: Record<string, string> = {
  N: 'ℕ',
  Z: 'ℤ',
  Q: 'ℚ',
  R: 'ℝ',
  C: 'ℂ',
  P: 'ℙ',
  H: 'ℍ',
  E: '𝔼'
}

const SYMBOLS: Record<string, string> = {
  cdot: '·',
  times: '×',
  div: '÷',
  pm: '±',
  mp: '∓',
  leq: '≤',
  le: '≤',
  geq: '≥',
  ge: '≥',
  neq: '≠',
  ne: '≠',
  approx: '≈',
  equiv: '≡',
  sim: '∼',
  propto: '∝',
  in: '∈',
  notin: '∉',
  ni: '∋',
  subset: '⊂',
  subseteq: '⊆',
  supset: '⊃',
  supseteq: '⊇',
  cup: '∪',
  cap: '∩',
  setminus: '∖',
  emptyset: '∅',
  varnothing: '∅',
  forall: '∀',
  exists: '∃',
  nexists: '∄',
  land: '∧',
  lor: '∨',
  neg: '¬',
  lnot: '¬',
  to: '→',
  rightarrow: '→',
  longrightarrow: '⟶',
  leftarrow: '←',
  leftrightarrow: '↔',
  Rightarrow: '⇒',
  Leftarrow: '⇐',
  Leftrightarrow: '⇔',
  mapsto: '↦',
  infty: '∞',
  partial: '∂',
  nabla: '∇',
  sum: '∑',
  prod: '∏',
  int: '∫',
  oint: '∮',
  cdots: '⋯',
  ldots: '…',
  dots: '…',
  vdots: '⋮',
  angle: '∠',
  perp: '⊥',
  parallel: '∥',
  deg: '°',
  alpha: 'α',
  beta: 'β',
  gamma: 'γ',
  delta: 'δ',
  epsilon: 'ε',
  varepsilon: 'ε',
  zeta: 'ζ',
  eta: 'η',
  theta: 'θ',
  iota: 'ι',
  kappa: 'κ',
  lambda: 'λ',
  mu: 'μ',
  nu: 'ν',
  xi: 'ξ',
  pi: 'π',
  rho: 'ρ',
  sigma: 'σ',
  tau: 'τ',
  upsilon: 'υ',
  phi: 'φ',
  varphi: 'φ',
  chi: 'χ',
  psi: 'ψ',
  omega: 'ω',
  Gamma: 'Γ',
  Delta: 'Δ',
  Theta: 'Θ',
  Lambda: 'Λ',
  Xi: 'Ξ',
  Pi: 'Π',
  Sigma: 'Σ',
  Phi: 'Φ',
  Psi: 'Ψ',
  Omega: 'Ω'
}

const SUPER: Record<string, string> = {
  '0': '⁰', '1': '¹', '2': '²', '3': '³', '4': '⁴', '5': '⁵', '6': '⁶', '7': '⁷', '8': '⁸',
  '9': '⁹', '+': '⁺', '-': '⁻', '=': '⁼', '(': '⁽', ')': '⁾', n: 'ⁿ', i: 'ⁱ'
}

const SUB: Record<string, string> = {
  '0': '₀', '1': '₁', '2': '₂', '3': '₃', '4': '₄', '5': '₅', '6': '₆', '7': '₇', '8': '₈',
  '9': '₉', '+': '₊', '-': '₋', '=': '₌', '(': '₍', ')': '₎', a: 'ₐ', e: 'ₑ', i: 'ᵢ', j: 'ⱼ',
  k: 'ₖ', m: 'ₘ', n: 'ₙ', o: 'ₒ', p: 'ₚ', r: 'ᵣ', s: 'ₛ', t: 'ₜ', u: 'ᵤ', x: 'ₓ'
}

/** Hoch-/Tiefstellung nur, wenn *jedes* Zeichen eine Entsprechung hat — sonst bleibt ^ bzw. _. */
function shift(body: string, table: Record<string, string>, mark: string): string {
  const out = [...body].map((ch) => table[ch])
  return out.every(Boolean) ? out.join('') : `${mark}${body.length > 1 ? `(${body})` : body}`
}

function convert(tex: string): string {
  let out = tex

  // Abstandsbefehle und Grössenanpassungen tragen im Fliesstext nichts bei.
  out = out.replace(/\\(left|right|big|Big|bigg|Bigg|displaystyle|limits)\b/g, '')
  out = out.replace(/\\[,;!: ]/g, ' ')

  out = out.replace(/\\mathbb\{([A-Z])\}/g, (_, letter: string) => BLACKBOARD[letter] ?? letter)
  out = out.replace(/\\(?:mathrm|mathbf|mathit|mathcal|mathsf|text|textbf|textit|operatorname)\{([^{}]*)\}/g, '$1')
  out = out.replace(/\\frac\{([^{}]*)\}\{([^{}]*)\}/g, '($1)/($2)')
  out = out.replace(/\\sqrt\{([^{}]*)\}/g, '√($1)')
  out = out.replace(/\\overline\{([^{}]*)\}/g, '$1̄')

  out = out.replace(/\^\{([^{}]*)\}/g, (_, body: string) => shift(body, SUPER, '^'))
  out = out.replace(/\^(\w)/g, (_, ch: string) => shift(ch, SUPER, '^'))
  out = out.replace(/_\{([^{}]*)\}/g, (_, body: string) => shift(body, SUB, '_'))
  out = out.replace(/_(\w)/g, (_, ch: string) => shift(ch, SUB, '_'))

  out = out.replace(/\\([A-Za-z]+)/g, (whole, name: string) => SYMBOLS[name] ?? name)
  // Klammern, die nur die Gruppierung markiert haben.
  out = out.replace(/[{}]/g, '')
  return out.replace(/\s{2,}/g, ' ').trim()
}

/**
 * Ersetzt $…$, $$…$$ und \(…\) im Text. Ein einzelnes $ ohne Gegenstück bleibt stehen — sonst
 * verschwände in „12 $ pro Monat" plötzlich Text.
 */
export function mathToUnicode(text: string): string {
  if (!text.includes('$') && !text.includes('\\(')) return text
  return text
    .replace(/\$\$([\s\S]+?)\$\$/g, (_, body: string) => convert(body))
    .replace(/\\\(([\s\S]+?)\\\)/g, (_, body: string) => convert(body))
    .replace(/\$([^$\n]+?)\$/g, (whole, body: string) =>
      // Nur was nach Formel aussieht: ein Befehl, oder kurz und ohne Satzzeichen.
      /\\/.test(body) || /^[A-Za-z0-9^_{}()+\-*/=<>,.\s|]+$/.test(body) ? convert(body) : whole
    )
}
