/**
 * Inspecteur : requête et réponse côte à côte, à la manière de Caido.
 * Chaque volet affiche la ligne de départ, les entêtes puis le corps, numéroté.
 * Le mode `Pretty` colore le corps JSON ; `Raw` montre le message reconstruit à l'identique.
 */

import { api } from '../lib/api'
import { b64decode, isTextual, toText } from '../lib/bytes'
import { displayUrl, formatBytes, formatMs } from '../lib/format'
import { selectedFlow, state, subscribe, toast } from '../state/store'
import type { Flow, Message, ResponseMessage } from '../types'
import { h, icons, mount, svg } from './dom'

type Mode = 'pretty' | 'raw'

let cache: { id: number; flow: Flow } | null = null
let requestMode: Mode = 'pretty'
let responseMode: Mode = 'pretty'
let root: HTMLElement | null = null
let onReplay: ((flow: Flow) => void) | null = null

export function renderDetail(target: HTMLElement, replay: (flow: Flow) => void) {
  root = target
  onReplay = replay
  target.classList.add('detail-pane')
  subscribe((_, changed) => {
    if (changed.has('selected')) {
      cache = null
      requestMode = 'pretty'
      responseMode = 'pretty'
      void draw()
    }
  })
  void draw()
}

async function draw() {
  if (!root) return
  const ref = selectedFlow()
  if (!ref) {
    mount(
      root,
      h(
        'div',
        { class: 'empty' },
        h('div', { class: 'big' }, 'Sélectionnez une requête'),
        h('div', { class: 'label' }, 'requête et réponse côte à côte'),
      ),
    )
    return
  }
  if (cache?.id !== ref.id) {
    mount(root, h('div', { class: 'detail-loading label' }, 'CHARGEMENT…'))
    try {
      const flow = await api.flow(ref.id)
      if (state.selected !== ref.id) return
      cache = { id: ref.id, flow }
    } catch (error) {
      mount(root, h('div', { class: 'empty' }, h('div', { class: 'big' }, 'Détail indisponible'), h('div', { class: 'label' }, String(error))))
      return
    }
  }
  const flow = cache.flow
  const response = flow.response

  const head = h(
    'div',
    { class: 'inspect-head' },
    h('span', { class: 'label-sm' }, `#${flow.id}`),
    h('span', { class: `method ${flow.method.toLowerCase()}` }, flow.method),
    h('span', { class: 'label-sm' }, response ? String(response.status) : '···'),
    h('span', { class: 'inspect-url mono truncate', attrs: { title: displayUrl(flow) } }, displayUrl(flow)),
    h('span', { class: 'flex-1' }),
    h('span', { class: 'label-sm dim' }, `${formatBytes(flow.responseSize)} · ${formatMs(flow.durationMs)}`),
    h(
      'button',
      {
        class: 'btn ghost sm',
        attrs: { title: 'Copier en curl' },
        on: { click: () => void copy(toCurl(flow)) },
      },
      svg(icons.copy),
      'Curl',
    ),
    h(
      'button',
      {
        class: 'btn sm solid',
        attrs: { title: 'Ouvrir dans le Replay (Ctrl+R)' },
        on: { click: () => onReplay?.(flow) },
      },
      svg(icons.replay),
      'Replay',
    ),
  )

  const compare = h(
    'div',
    { class: 'compare' },
    pane({
      title: 'Request',
      meta: `${flow.request.headers.length} entêtes · ${formatBytes(flow.request.size)}`,
      mode: requestMode,
      onMode: (value) => {
        requestMode = value
        void draw()
      },
      body: (mode) => renderMessage(flow, flow.request, null, mode),
    }),
    pane({
      title: 'Response',
      meta: response ? `${response.status} · ${formatBytes(response.size)}` : 'en attente',
      mode: responseMode,
      disabled: !response,
      onMode: (value) => {
        responseMode = value
        void draw()
      },
      body: (mode) =>
        response
          ? renderMessage(flow, response, response, mode)
          : h('div', { class: 'empty small' }, h('div', { class: 'label' }, 'réponse en attente')),
    }),
  )

  const issues = flow.issues.length
    ? h('div', { class: 'issues' }, ...flow.issues.map((issue) => h('div', { class: 'label-sm issue' }, issue)))
    : null

  mount(root, head, compare, issues)
}

interface PaneOptions {
  title: string
  meta: string
  mode: Mode
  disabled?: boolean
  onMode: (mode: Mode) => void
  body: (mode: Mode) => HTMLElement
}

function pane(options: PaneOptions): HTMLElement {
  const modes = h('div', { class: 'segmented' })
  for (const value of ['pretty', 'raw'] as const) {
    modes.append(
      h(
        'button',
        {
          class: `seg${options.mode === value ? ' on' : ''}`,
          attrs: { disabled: options.disabled },
          on: { click: () => options.onMode(value) },
        },
        value === 'pretty' ? 'Pretty' : 'Raw',
      ),
    )
  }
  return h(
    'section',
    { class: 'compare-pane' },
    h(
      'div',
      { class: 'compare-head' },
      h('span', { class: 'compare-title' }, options.title),
      h('span', { class: 'label-sm' }, options.meta),
      h('span', { class: 'flex-1' }),
      modes,
    ),
    h('div', { class: 'compare-body' }, options.body(options.mode)),
  )
}

/** Un message : ligne de départ, entêtes, corps — en mode Pretty ou Raw. */
function renderMessage(flow: Flow, message: Message, response: ResponseMessage | null, mode: Mode): HTMLElement {
  const startLine = response
    ? `${response.httpVersion} ${response.status} ${response.reason}`
    : `${flow.method} ${flow.target || '/'} HTTP/1.1`

  const bytes = b64decode(message.body)
  const textual = isTextual(bytes)
  const text = textual ? toText(bytes) : ''

  if (mode === 'raw') {
    const lines = [startLine, ...message.headers.map(([name, value]) => `${name}: ${value}`), '']
    if (bytes.length) {
      if (textual) lines.push(text)
      else lines.push(base64Preview(message.body))
    }
    return codeView(lines.join('\n'), false, textual)
  }

  const list = h(
    'div',
    { class: 'msg-list' },
    lineRow(1, startLine, 'start-line'),
    ...message.headers.map(([name, value], index) =>
      lineRow(index + 2, '', 'header-row', h('span', { class: 'header-name mono' }, name), h('span', { class: 'header-value mono' }, value)),
    ),
  )

  const bodyBlock = bytes.length
    ? h(
        'div',
        { class: 'body-block' },
        h(
          'div',
          { class: 'body-toolbar' },
          h('span', { class: 'label-sm' }, `${message.kind.toUpperCase()} · ${formatBytes(message.size)}`),
          h('span', { class: 'flex-1' }),
          textual
            ? h('button', { class: 'btn ghost sm', on: { click: () => void copy(text) } }, svg(icons.copy), 'Copier')
            : h('span', { class: 'label-sm' }, 'BINAIRE'),
        ),
        textual
          ? codeView(prettyBody(text, message.kind), message.kind === 'json' || message.kind === 'javascript', true)
          : codeView(base64Preview(message.body), false, false),
      )
    : h('div', { class: 'label-sm body-empty' }, 'corps vide')

  return h('div', { class: 'msg' }, list, bodyBlock)
}

/** Ligne unique d'entête : numéro de ligne, puis contenu sur deux colonnes nom / valeur. */
function lineRow(no: number, text: string, variant: string, ...cells: Array<HTMLElement | string>): HTMLElement {
  return h(
    'div',
    { class: `header-row ${variant}` },
    h('span', { class: 'line-no num' }, String(no)),
    ...(cells.length ? cells : [h('span', { class: 'header-value mono' }, text)]),
  )
}

/** Bloc de code avec gouttière de numéros (coloration JSON optionnelle). */
function codeView(text: string, highlight: boolean, textual: boolean): HTMLElement {
  const lines = text.split('\n')
  const pre = h('pre', { class: 'code mono' })
  const gutter = h('div', { class: 'code-gutter num', attrs: { 'aria-hidden': 'true' } })
  const content = h('div', { class: 'code-lines' })
  for (let i = 0; i < lines.length; i++) {
    gutter.append(h('span', {}, String(i + 1)))
    if (highlight && textual) content.append(h('span', { class: 'code-line' }, highlightJson(lines[i])), '\n')
    else content.append(h('span', { class: 'code-line' }, lines[i]), '\n')
  }
  pre.append(gutter, content)
  return pre
}

/** JSON reformatté sur 2 espaces (les autres types restent tels quels). */
function prettyBody(text: string, kind: Message['kind']): string {
  if (kind !== 'json') return text
  try {
    return JSON.stringify(JSON.parse(text), null, 2)
  } catch {
    return text
  }
}

/** Corps binaire : aperçu hexadécimal (16 octets par ligne, offset inclus). */
function base64Preview(body: string): string {
  const bytes = b64decode(body).subarray(0, 4096)
  const lines: string[] = []
  for (let offset = 0; offset < bytes.length; offset += 16) {
    const slice = bytes.subarray(offset, offset + 16)
    const hex = Array.from(slice, (b) => b.toString(16).padStart(2, '0')).join(' ')
    const ascii = Array.from(slice, (b) => (b >= 0x20 && b < 0x7f ? String.fromCharCode(b) : '.')).join('')
    lines.push(`${offset.toString(16).padStart(6, '0')}  ${hex.padEnd(47)}  ${ascii}`)
  }
  return lines.join('\n')
}

const TOKEN = /("(?:\\.|[^"\\])*")(\s*:)?|(-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?)|\b(true|false|null)\b/g

/** Coloration JSON : clés en information, chaînes en « ok », littéraux en alerte. */
export function highlightJson(text: string): DocumentFragment {
  const fragment = document.createDocumentFragment()
  let index = 0
  for (const match of text.matchAll(TOKEN)) {
    const at = match.index ?? 0
    if (at > index) fragment.append(text.slice(index, at))
    const [, string, colon, number, literal] = match
    if (string) {
      fragment.append(h('span', { class: colon ? 'tok-key' : 'tok-string' }, string), colon ?? '')
    } else {
      fragment.append(h('span', { class: 'tok-lit' }, number ?? literal ?? match[0]))
    }
    index = at + match[0].length
  }
  fragment.append(text.slice(index))
  return fragment
}

/** Équivalent curl de la requête. */
export function toCurl(flow: Flow): string {
  const lines = [`curl -X ${flow.method} '${displayUrl(flow)}'`]
  for (const [name, value] of flow.request.headers) {
    if (name.toLowerCase() === 'content-length') continue
    lines.push(`  -H '${name}: ${value.replace(/'/g, `'\\''`)}'`)
  }
  const bytes = b64decode(flow.request.body)
  if (bytes.length && isTextual(bytes)) {
    const body = toText(bytes)
    lines.push(`  --data-raw '${body.replace(/'/g, `'\\''`)}'`)
  }
  return lines.join(' \\\n')
}

async function copy(text: string) {
  try {
    await navigator.clipboard.writeText(text)
    toast('Copié dans le presse-papiers')
  } catch (error) {
    toast(`Copie impossible : ${error}`, 'error')
  }
}
