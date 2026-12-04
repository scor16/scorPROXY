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

const VALUES =
  /"(?:\\.|[^"\\])*"|\/\/[^\n]*|\b(?:true|false|null)\b|-?\b\d+(?:\.\d+)?(?:[eE][+-]?\d+)?\b|&[a-z#0-9]+;/gi

/** Colore une ligne sans distinguer les noms : valeurs d'entêtes, corps JSON, URL, balises. */
function paintValues(text: string): DocumentFragment {
  const fragment = document.createDocumentFragment()
  let index = 0
  for (const match of text.matchAll(VALUES)) {
    const at = match.index ?? 0
    if (at > index) fragment.append(text.slice(index, at))
    const token = match[0]
    let cls = 'tok-lit'
    if (token.startsWith('"')) cls = 'tok-string'
    else if (token.startsWith('//')) cls = 'tok-comment'
    else if (token.startsWith('&')) cls = 'tok-keyword'
    fragment.append(h('span', { class: cls }, token))
    index = at + token.length
  }
  fragment.append(text.slice(index))
  return fragment
}

/** Corps d'une ligne : vide si la ligne est vide, sinon coloration des valeurs. */
function paintBody(text: string): Node {
  if (!text.trim()) return document.createTextNode('')
  return paintValues(text)
}

/**
 * Ligne de départ (`GET /chemin HTTP/1.1`, `HTTP/1.1 200 OK`) : la méthode ou le code de
 * statut est coloré, la cible et la version restent lisibles.
 */
function paintStartLine(line: string): Node {
  const at = line.indexOf(' ')
  if (at <= 0) return paintValues(line)
  return h('span', {}, h('span', { class: 'tok-keyword' }, line.slice(0, at)), paintValues(line.slice(at)))
}

/** Une entête du fil : le nom reste lisibles, la valeur est colorée. */
function paintHeader(line: string): Node {
  const at = line.indexOf(':')
  if (at <= 0) return paintValues(line)
  return h('span', {}, h('span', { class: 'tok-key' }, line.slice(0, at)), paintValues(line.slice(at)))
}

/* --------------------------------- lecture --------------------------------- */

/** Rendu lecture seule, numéroté : ligne de départ, entêtes, puis corps. */
export function MessageView(parts: MessageParts, mode: Mode = 'pretty'): HTMLElement {
  const root = h('div', { class: `msg-view ${mode}` })
  const plain = mode === 'raw'
  const aligned = mode === 'fancy'
  const rows: Array<[string, Node]> = []
  rows.push([parts.start, plain ? document.createTextNode(parts.start) : paintStartLine(parts.start)])
  for (const [name, value] of parts.headers) {
    const text = aligned ? `${name.padEnd(26, ' ')}${value}` : `${name}: ${value}`
    rows.push([text, plain ? document.createTextNode(text) : paintHeader(text)])
  }
  rows.push(['', document.createTextNode('')])
  // Pretty : le corps JSON arrive déjà lisible du journal (ou de l'écho) ; un JSON resté
  // compact est reformaté ici. Too pretty applique en plus l'alignement des entêtes.
  const body = prettyBody(parts, aligned)
  if (body.length) {
    for (const line of body.split('\n')) rows.push([line, plain ? document.createTextNode(line) : paintBody(line)])
  }
  rows.forEach(([text, node], index) => root.append(line(index + 1, text, node)))
  return root
}

/**
 * JSON indenté sur deux espaces. Un objet ou un tableau d'une seule ligne sans caractère
 * d'échappement (« corps compact », jusqu'à 88 caractères) reste sur une ligne ; tout le
 * reste est reformaté. Les autres corps restent tels quels.
 */
const COMPACT_JSON = /^\s*(\{|\[)[^\n]*$/

function prettyBody(parts: MessageParts, force = false): string {
  if (parts.kind !== 'json' || COMPACT_JSON.test(parts.body)) return parts.body
  try {
    const value: unknown = JSON.parse(parts.body)
    const flat = JSON.stringify(value)
    if (!force && flat.length <= 88 && flat === parts.body.trim()) return parts.body
    return JSON.stringify(value, null, 2)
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
  const area = h('textarea', { class: 'msg-input mono', attrs: { spellcheck: 'false', wrap: 'off' } })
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
  const text = options.value
  const fragment = document.createDocumentFragment()
  const firstBlank = (text.indexOf('\n\n') + 1) || text.length
  let index = 0
  for (const raw of text.split('\n')) {
    if (index === 0) fragment.append(paintValues(raw))
    else if (index < firstBlank) fragment.append(paintHeader(raw))
    else fragment.append(paintBody(raw))
    fragment.append(document.createTextNode('\n'))
    index += raw.length + 1
  }
  return fragment
}
