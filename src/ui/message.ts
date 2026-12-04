/**
 * Message HTTP partagé par l'inspecteur et le repeater : reconstruction en texte (ligne de
 * départ, entêtes, corps), coloration dite « raw » (URL, noms d'entêtes, JSON, XML),
 * rendu lecture seule avec gouttière, et éditeur superposé (textarea transparent sur un
 * calque coloré, défilement synchronisé).
 */

import type { BodyKind } from '../types'
import { h } from './dom'

/**
 * `pretty` : message tel qu'au fil, coloré (défaut) ;
 * `fancy` : entêtes alignés et JSON reformaté (« Too pretty ») ;
 * `raw` : octet pour octet, sans couleur.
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

/** Sépare un message affichable en ses trois morceaux (lignes vides de tête ignorées). */
export function splitMessage(text: string, kind: BodyKind, binary = false): MessageParts {
  const lines = text.replace(/\r\n/g, '\n').split('\n')
  let index = 0
  // Lignes vides de tête : un envoi qui commence par un saut de ligne (curseur ou copier-coller).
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

/** Texte éditable d'un message (ce qui part sur le fil, ligne de départ incluse). */
export function messageText(parts: MessageParts): string {
  return [parts.start, ...parts.headers.map(([name, value]) => `${name}: ${value}`), '', parts.body].join('\n')
}

/** Reparse un texte édité : ligne de départ, entêtes, corps. */
export function parseMessage(text: string): MessageParts {
  const lines = text.replace(/\r\n/g, '\n').split('\n')
  const start = lines.shift() ?? ''
  const headers: Array<[string, string]> = []
  let index = 0
  for (; index < lines.length; index++) {
    const line = lines[index]
    if (!line.trim()) {
      index++
      break
    }
    const at = line.indexOf(':')
    // Une ligne d'en-tête déplacée par le curseur devient une ligne de corps : on s'arrête.
    if (at <= 0) break
    headers.push([line.slice(0, at).trim(), line.slice(at + 1).trim()])
  }
  return { start, headers, body: lines.slice(index).join('\n'), kind: 'text', binary: false }
}

/* ------------------------------- coloration -------------------------------- */

const TOKEN =
  /"(?:\\.|[^"\\])*"(?=\s*:)|\/\/[^\n]*|\b(?:true|false|null)\b|-?\b\d+(?:\.\d+)?(?:[eE][+-]?\d+)?\b|<[^>\n]*>|[\w-]+(?=:)/g

/** Surligne une ligne selon le type du corps. `headers` : la ligne est un entête. */
function paint(text: string, kind: BodyKind | null): DocumentFragment {
  const fragment = document.createDocumentFragment()
  if (kind === 'html' || kind === 'xml') {
    let index = 0
    for (const match of text.matchAll(/<\/?[^>]+>|&[a-z#0-9]+;/gi)) {
      const at = match.index ?? 0
      if (at > index) fragment.append(text.slice(index, at))
      fragment.append(h('span', { class: match[0].startsWith('&') ? 'tok-lit' : 'tok-keyword' }, match[0]))
      index = at + match[0].length
    }
    fragment.append(text.slice(index))
    return fragment
  }
  if (kind === 'form') {
    for (const [i, piece] of text.split(/([&=])/).entries()) {
      fragment.append(i % 2 === 0 ? h('span', { class: 'tok-key' }, piece) : piece)
    }
    return fragment
  }
  if (kind == null) return fragment
  let index = 0
  for (const match of text.matchAll(TOKEN)) {
    const at = match.index ?? 0
    if (at > index) fragment.append(text.slice(index, at))
    const token = match[0]
    let cls = 'tok-key'
    if (token.startsWith('"')) cls = 'tok-string'
    else if (token.startsWith('//')) cls = 'tok-comment'
    else if (token === 'true' || token === 'false' || token === 'null') cls = 'tok-lit'
    fragment.append(h('span', { class: cls }, token))
    index = at + token.length
  }
  fragment.append(text.slice(index))
  return fragment
}

function paintHeaders(line: string): Node {
  const at = line.indexOf(':')
  if (at <= 0) return paint(line, null)
  return h('span', {}, h('span', { class: 'tok-key' }, line.slice(0, at)), line.slice(at))
}

/* --------------------------------- lecture --------------------------------- */

/** Rendu lecture seule, numéroté : ligne de départ, entêtes, puis corps (format Curl). */
export function MessageView(parts: MessageParts, mode: Mode = 'pretty'): HTMLElement {
  const root = h('div', { class: `msg-view ${mode}` })
  const pretty = mode === 'pretty'
  const lined = h('div', { class: 'msg-lines' })
  let no = 0
  const push = (text: string, content: Node) => {
    no += 1
    lined.append(line(no, text, content))
  }
  // Pretty suit la numérotation Curl (`curl -v`) : en-tête, entêtes, ligne vide, corps.
  // Too pretty et Raw gardent le message affiché (corps sur plusieurs lignes) avec sa
  // gouttière continue.
  if (pretty) {
    push(parts.start, paint(parts.start, null))
    for (const [name, value] of parts.headers) {
      const text = `${name}: ${value}`
      push(text, paintHeaders(text))
    }
    push('', document.createTextNode(''))
    const body = prettyBody(parts)
    if (body.length) body.split('\n').forEach((text) => push(text, text.trim() ? paint(text, parts.kind) : document.createTextNode('')))
  } else if (mode === 'fancy') {
    push(parts.start, paint(parts.start, null))
    for (const [name, value] of parts.headers) {
      const text = `${name.padEnd(26, ' ')}${value}`
      push(text, paintHeaders(text))
    }
    push('', document.createTextNode(''))
    const body = prettyBody(parts)
    if (body.length) body.split('\n').forEach((text) => push(text, text.trim() ? paint(text, parts.kind) : document.createTextNode('')))
  } else {
    push(parts.start, document.createTextNode(parts.start))
    for (const [name, value] of parts.headers) push(`${name}: ${value}`, document.createTextNode(`${name}: ${value}`))
    push('', document.createTextNode(''))
    if (parts.body.length) parts.body.split('\n').forEach((text) => push(text, document.createTextNode(text)))
  }
  root.append(lined)
  return root
}

/** JSON indenté sur deux espaces ; les autres corps restent tels quels. */
function prettyBody(parts: MessageParts): string {
  if (parts.kind !== 'json') return parts.body
  try {
    return JSON.stringify(JSON.parse(parts.body), null, 2)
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

/** Mode par défaut d'un message : Pretty (même pour un corps binaire). */
export function modeFor(_parts: MessageParts): Mode {
  return 'pretty'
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
  const repaint = () => mountLines(paintLayer, area.value, options.kind)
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

/** Peint chaque ligne : ligne de départ, entêtes, puis corps (bloc séparé par une ligne vide). */
function mountLines(target: HTMLElement, text: string, kind: BodyKind) {
  const lines = text.split('\n')
  let headersEnd = -1
  for (let index = 1; index < lines.length; index++) {
    if (!lines[index].trim()) {
      headersEnd = index
      break
    }
  }
  target.replaceChildren()
  lines.forEach((lineText, index) => {
    let node: Node
    if (index === 0) node = paint(lineText, null)
    else if (headersEnd < 0 || index < headersEnd) node = paintHeaders(lineText)
    else node = paint(lineText, kind)
    target.append(node)
    target.append(document.createTextNode('\n'))
  })
}
