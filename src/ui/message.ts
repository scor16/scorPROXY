/**
 * Message HTTP partagé par l'inspecteur et le repeater : reconstruction en texte (ligne de
 * départ, entêtes, corps), coloration, rendu lecture seule numéroté et éditeur superposé
 * (`<textarea>` transparent sur un calque coloré, défilement synchronisé).
 *
 * La numérotation suit celle d'un message HTTP tel qu'on l'affiche avec curl : ligne de
 * départ (1), entêtes (2…), ligne vide puis corps. Aucune ligne ne reste vide en tête.
 */

import type { BodyKind } from '../types'
import { h } from './dom'

/**
 * `pretty` : message tel qu'au fil, coloré (défaut) ;
 * `fancy` : entêtes alignés et JSON reformaté (« Too pretty ») ;
 * `raw` : message tel quel, sans couleur.
 */
export type Mode = 'pretty' | 'fancy' | 'raw'

/** Modes proposés, dans l'ordre des onglets (Pretty par défaut). */
export const MODES: ReadonlyArray<{ value: Mode; label: string; title: string }> = [
  { value: 'pretty', label: 'Pretty', title: 'Message tel qu’au fil, coloré' },
  { value: 'fancy', label: 'Too pretty', title: 'Entêtes alignés, corps reformaté' },
  { value: 'raw', label: 'Raw', title: 'Octet pour octet, sans couleur' },
]

/** Un message prêt à l'affichage : ses trois morceaux restent séparés pour le rendu. */
export interface MessageParts {
  start: string
  headers: Array<[string, string]>
  /** Corps décodé (UTF-8), vide si binaire. */
  body: string
  /** Type du corps : pilote la coloration. */
  kind: BodyKind
  /** Corps binaire : aperçu rendu tel quel, sans coloration. */
  binary: boolean
}

/** Mode par défaut d'un message : Pretty. */
export function modeFor(_parts: MessageParts): Mode {
  return 'pretty'
}

/** Mémorise une position de séparateur (pixels) par écran, écriture différée. */
let pendingSplit: number | undefined
export function rememberSeparator(at: string, value: number, axis: 'x' | 'y' = 'x') {
  window.clearTimeout(pendingSplit)
  pendingSplit = window.setTimeout(() => {
    try {
      localStorage.setItem(axis === 'y' ? `scorproxy.split.${at}.bottom` : `scorproxy.split.${at}`, String(Math.round(value)))
    } catch {
      // Stockage absent : le réglage vaut pour la session seulement.
    }
  }, 150)
}

/* -------------------------- découpage et texte ----------------------------- */

/**
 * Sépare un message en ligne de départ, entêtes et corps. Les lignes vides de tête sont
 * ignorées (texte collé qui commence par un saut de ligne) : la ligne 1 porte toujours la
 * ligne de départ. Une ligne sans « nom: valeur » termine le bloc d'entêtes et ouvre le corps.
 */
export function splitMessage(text: string, kind: BodyKind, binary = false): MessageParts {
  const lines = text.replace(/\r\n/g, '\n').split('\n')
  let index = 0
  while (index < lines.length && !lines[index].trim()) index++
  const start = (lines[index++] ?? '').trim()
  const headers: Array<[string, string]> = []
  for (; index < lines.length; index++) {
    const line = lines[index]
    // Ligne vide ou ligne sans « nom: valeur » : le corps commence ici (lignes vides ignorées).
    if (!line.trim()) {
      index++
      break
    }
    const at = line.indexOf(':')
    if (at <= 0) break
    headers.push([line.slice(0, at).trim(), line.slice(at + 1).trim()])
  }
  return { start, headers, body: lines.slice(index).join('\n'), kind, binary }
}

/** Reparse un texte édité (mêmes règles que `splitMessage`). */
export function parseMessage(text: string): MessageParts {
  return splitMessage(text, 'text')
}

/** Texte éditable d'un message (ce qui part sur le fil, ligne de départ incluse). */
export function messageText(parts: MessageParts): string {
  return [parts.start, ...parts.headers.map(([name, value]) => `${name}: ${value}`), '', parts.body].join('\n')
}

/* ------------------------------- coloration -------------------------------- */

/** Ligne de départ : la méthode (ou le statut) en bleu, la cible et la version en blanc. */
function paintStartLine(line: string): Node {
  const at = line.indexOf(' ')
  if (at <= 0) return document.createTextNode(line)
  return h('span', {}, h('span', { class: 'tok-key' }, line.slice(0, at)), line.slice(at))
}

/** Un fragment d'une ligne JSON, coloré par type (clé, chaîne, nombre, littéral). */
const JSON_TOKEN = /("(?:\\.|[^"\\])*")(\s*:)?|\b(?:true|false|null)\b|-?\b\d+(?:\.\d+)?(?:[eE][+-]?\d+)?\b/g

function paintJson(text: string): Node {
  const fragment = document.createDocumentFragment()
  let index = 0
  for (const match of text.matchAll(JSON_TOKEN)) {
    const at = match.index ?? 0
    if (at > index) fragment.append(text.slice(index, at))
    const [, string, colon, number] = match
    if (string) {
      fragment.append(h('span', { class: colon ? 'tok-key' : 'tok-string' }, string), colon ?? '')
    } else {
      const token = match[0]
      const cls = token === 'true' || token === 'false' || token === 'null' ? 'tok-keyword' : 'tok-lit'
      fragment.append(h('span', { class: cls }, number ?? token))
    }
    index = at + match[0].length
  }
  fragment.append(text.slice(index))
  return fragment
}

/** Entête : le nom en bleu, la valeur en blanc, sans autre couleur. */
function paintHeader(line: string): Node {
  const at = line.indexOf(':')
  if (at <= 0) return document.createTextNode(line)
  return h('span', {}, h('span', { class: 'tok-key' }, line.slice(0, at)), line.slice(at))
}

/* --------------------------------- lecture --------------------------------- */

/** Rendu lecture seule, numéroté : ligne de départ, entêtes, puis corps. */
export function MessageView(parts: MessageParts, mode: Mode = 'pretty'): HTMLElement {
  const root = h('div', { class: `msg-view ${mode}` })
  const plain = mode === 'raw'
  const aligned = mode === 'fancy'
  const rows: Array<[string, Node]> = []
  rows.push([parts.start, paintStartLine(parts.start)])
  for (const [name, value] of parts.headers) {
    const text = aligned ? `${name.padEnd(26, ' ')}${value}` : `${name}: ${value}`
    rows.push([text, plain ? document.createTextNode(text) : paintHeader(text)])
  }
  rows.push(['', document.createTextNode('')])
  // Pretty : le corps JSON est reformaté selon sa largeur (même règle que le journal).
  // Raw garde le corps tel qu'il a été reçu.
  const body = plain ? parts.body : prettyBody(parts)
  if (body.length) {
    const json = !plain && parts.kind === 'json'
    for (const text of body.split('\n')) rows.push([text, json ? paintJson(text) : document.createTextNode(text)])
  }
  rows.forEach(([text, node], index) => root.append(line(index + 1, text, node)))
  return root
}

/**
 * JSON indenté sur deux espaces. Un objet ou un tableau d'une seule ligne sans caractère
 * d'échappement (« corps compact », jusqu'à 88 caractères) reste sur une ligne ; tout le
 * reste est reformaté. Les autres corps restent tels quels.
 */
/**
 * Même règle que la réindentation du journal : un conteneur JSON au-delà de 88 caractères
 * est écrit sur plusieurs lignes, un corps court reste sur une ligne. S'applique au trafic
 * comme au replay (le replay ne passe pas par le journal).
 */
const JSON_WIDTH = 88

/** Largeur du plus large conteneur d'une valeur JSON (sans indentation). */
function widestContainer(value: unknown): number {
  if (Array.isArray(value)) {
    const inner = value.reduce((max, item) => Math.max(max, widestContainer(item)), 0)
    return Math.max(JSON.stringify(value).length, inner ? inner + 2 : 0)
  }
  if (value && typeof value === 'object') {
    const entries = Object.entries(value as Record<string, unknown>)
    const inner = entries.reduce((max, [key, item]) => Math.max(max, JSON.stringify(key).length + widestContainer(item) + 3), 0)
    return Math.max(JSON.stringify(value).length, inner ? inner + 2 : 0)
  }
  return JSON.stringify(value)?.length ?? 0
}

function prettyBody(parts: MessageParts): string {
  if (parts.kind !== 'json') return parts.body
  try {
    const value: unknown = JSON.parse(parts.body)
    return widestContainer(value) > JSON_WIDTH ? JSON.stringify(value, null, 2) : JSON.stringify(value)
  } catch {
    return parts.body
  }
}

function line(no: number, copyText: string, content: Node): HTMLElement {
  return h(
    'div',
    { class: 'msg-line' },
    h('span', { class: 'msg-no' }, String(no)),
    h('span', { class: 'msg-code' }, content),
    h('span', { class: 'msg-copy' }, copyText),
  )
}

/* --------------------------------- édition --------------------------------- */

export interface EditorOptions {
  label: string
  value: string
  /** Type du corps : pilote la coloration de l'éditeur. */
  kind: BodyKind
  binary: boolean
  extra?: Node[]
  onInput: (text: string) => void
}

/** Éditeur de texte coloré : `<textarea>` transparent sur un calque surligné. */
export function MessageEditor(options: EditorOptions): HTMLElement {
  const head = h(
    'div',
    { class: 'msg-head' },
    h('span', { class: 'label' }, options.label),
    h('span', { class: 'label-sm' }, `${options.value.split('\n').length} lignes`),
    h('span', { class: 'flex-1' }),
    ...(options.extra ?? []),
  )
  if (options.binary) {
    const area = h('textarea', { class: 'input editor mono', attrs: { spellcheck: 'false' } })
    area.value = options.value
    area.addEventListener('input', () => options.onInput(area.value))
    return h('section', { class: 'msg-editor plain' }, head, area)
  }
  const area = h('textarea', {
    class: 'msg-input mono',
    attrs: { spellcheck: 'false', wrap: 'off', title: 'Ligne de départ, entêtes, ligne vide, corps' },
  })
  // Une entête tapée en premier (avant la ligne de départ) se perdrait à l'envoi : on la garde.
  area.addEventListener('paste', (event) => {
    const text = event.clipboardData?.getData('text/plain') ?? ''
    if (!text.includes('\n') || area.selectionStart > 0) return
    event.preventDefault()
    area.setRangeText(text.trimEnd(), 0, 0, 'end')
    area.dispatchEvent(new Event('input'))
  })
  const paintLayer = h('pre', { class: 'msg-paint mono', attrs: { 'aria-hidden': 'true' } })
  area.value = options.value
  const repaint = () => paintLayer.replaceChildren(colored(options))
  const sync = () => {
    paintLayer.scrollTop = area.scrollTop
    paintLayer.scrollLeft = area.scrollLeft
  }
  area.addEventListener('input', () => {
    options.onInput(area.value)
    repaint()
  })
  area.addEventListener('scroll', sync)
  repaint()
  return h('section', { class: 'msg-editor' }, head, h('div', { class: 'msg-editbox' }, paintLayer, area))
}

/**
 * Calque coloré de l'éditeur. Il suit le texte caractère pour caractère (retours à la ligne
 * compris) pour que le curseur du champ transparent tombe sur le bon caractère.
 */
function colored(options: EditorOptions): DocumentFragment {
  const fragment = document.createDocumentFragment()
  const lines = options.value.split('\n')
  // Même frontière que `splitMessage` : la ligne de départ, puis les entêtes, puis le corps.
  let inHeaders = true
  lines.forEach((raw, index) => {
    if (index === 0) {
      fragment.append(paintStartLine(raw))
    } else if (!inHeaders || !raw.trim()) {
      inHeaders = false
      fragment.append(document.createTextNode(raw))
    } else {
      const at = raw.indexOf(':')
      if (at <= 0) {
        inHeaders = false
        fragment.append(document.createTextNode(raw))
      } else {
        fragment.append(paintHeader(raw))
      }
    }
    fragment.append(document.createTextNode('\n'))
  })
  return fragment
}
