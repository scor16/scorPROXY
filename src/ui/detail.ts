/**
 * Inspecteur : requête / réponse du flux sélectionné, onglets Entêtes et Corps, corps
 * décodé (JSON coloré, HTML, texte), copie, export curl et envoi vers le Replay.
 */

import { api } from '../lib/api'
import { b64decode, isTextual, toText } from '../lib/bytes'
import { displayUrl, formatBytes, formatMs } from '../lib/format'
import { selectedFlow, state, subscribe, toast } from '../state/store'
import type { Flow, Message } from '../types'
import { h, icons, mount, svg } from './dom'

type Tab = 'headers' | 'body'
type Side = 'request' | 'response'

let cache: { id: number; flow: Flow } | null = null
let tab: Tab = 'headers'
let side: Side = 'request'
let root: HTMLElement | null = null
let onReplay: ((flow: Flow) => void) | null = null

export function renderDetail(target: HTMLElement, replay: (flow: Flow) => void) {
  root = target
  onReplay = replay
  target.classList.add('detail-pane')
  subscribe((_, changed) => {
    if (changed.has('selected')) {
      cache = null
      tab = 'headers'
      side = 'request'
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
        h('div', { class: 'label' }, 'entêtes, corps, replay'),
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
  if (side === 'response' && !response) side = 'request'
  const message = side === 'response' && response ? response : flow.request

  const segments = h('div', { class: 'segments' })
  const segment = (value: Side, label: string, meta: string, disabled = false) =>
    h(
      'button',
      {
        class: `seg${side === value ? ' on' : ''}`,
        attrs: { disabled },
        on: { click: () => { side = value; void draw() } },
      },
      h('span', { class: 'seg-label' }, label),
      h('span', { class: 'seg-meta' }, meta),
    )
  segments.append(
    segment('request', 'Requête', `${flow.request.headers.length} entêtes · ${formatBytes(flow.request.size)}`),
    segment('response', 'Réponse', response ? `${response.status} · ${formatBytes(response.size)}` : 'en attente', !response),
  )

  const tabs = h('div', { class: 'tabs' })
  for (const [value, label] of [['headers', 'Entêtes'], ['body', 'Corps']] as const) {
    tabs.append(
      h(
        'button',
        { class: `tab${tab === value ? ' on' : ''}`, attrs: { role: 'tab' }, on: { click: () => { tab = value; void draw() } } },
        label,
      ),
    )
  }

  const content = h('div', { class: 'detail-content' })
  content.append(tab === 'headers' ? renderHeaders(message, side === 'response' ? response : null) : renderBody(message))

  const head = h(
    'div',
    { class: 'detail-head' },
    h(
      'div',
      { class: 'detail-line' },
      h('span', { class: `method ${flow.method.toLowerCase()}` }, flow.method),
      h('span', { class: 'detail-url truncate mono', attrs: { title: displayUrl(flow) } }, displayUrl(flow)),
      h('span', { class: 'flex-1' }),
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
    ),
    h(
      'div',
      { class: 'detail-meta' },
      meta('Client', flow.client),
      meta('Reçu', formatBytes(flow.responseSize)),
      meta('Durée', formatMs(flow.durationMs)),
      meta('Échange', `#${flow.seq}`),
    ),
  )

  const issues = flow.issues.length
    ? h('div', { class: 'issues' }, ...flow.issues.map((issue) => h('div', { class: 'label-sm issue' }, issue)))
    : null

  mount(root, head, segments, tabs, content, issues)
}

function meta(label: string, value: string): HTMLElement {
  return h('div', { class: 'meta-item' }, h('span', { class: 'label-sm' }, label), h('span', { class: 'meta-value mono truncate' }, value))
}

function renderHeaders(message: Message, response: { httpVersion: string; status: number; reason: string } | null): HTMLElement {
  const list = h('div', { class: 'headers-list' })
  if (response) {
    list.append(
      h(
        'div',
        { class: 'header-row start-line' },
        h('span', { class: 'header-name' }, 'STATUT'),
        h('span', { class: 'header-value mono' }, `${response.httpVersion} ${response.status} ${response.reason}`),
      ),
    )
  }
  for (const [name, value] of message.headers) {
    list.append(
      h('div', { class: 'header-row' }, h('span', { class: 'header-name mono' }, name), h('span', { class: 'header-value mono' }, value)),
    )
  }
  if (!message.headers.length) list.append(h('div', { class: 'empty small' }, h('div', { class: 'label' }, 'aucun entête')))
  return list
}

function renderBody(message: Message): HTMLElement {
  const bytes = b64decode(message.body)
  if (!bytes.length) return h('div', { class: 'empty small' }, h('div', { class: 'label' }, 'corps vide'))

  const toolbar = h(
    'div',
    { class: 'body-toolbar' },
    h('span', { class: 'label-sm' }, `${message.kind.toUpperCase()} · ${formatBytes(message.size)}`),
    h('span', { class: 'flex-1' }),
    isTextual(bytes)
      ? h('button', { class: 'btn ghost sm', on: { click: () => void copy(toText(bytes)) } }, svg(icons.copy), 'Copier')
      : h('span', { class: 'label-sm' }, 'BINAIRE'),
  )

  const pre = h('pre', { class: 'body-view mono' })
  if (!isTextual(bytes)) {
    pre.textContent = base64Preview(message.body)
  } else {
    const text = toText(bytes)
    if (message.kind === 'json' || message.kind === 'javascript') pre.append(highlightJson(text))
    else pre.textContent = text
  }
  return h('div', { class: 'body-wrap' }, toolbar, pre)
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
  let pretty = text
  try {
    pretty = JSON.stringify(JSON.parse(text), null, 2)
  } catch {
    // Non strict : on colore quand même les motifs reconnus.
  }
  const fragment = document.createDocumentFragment()
  let index = 0
  for (const match of pretty.matchAll(TOKEN)) {
    const at = match.index ?? 0
    if (at > index) fragment.append(pretty.slice(index, at))
    const [, string, colon, number, literal] = match
    if (string) {
      fragment.append(h('span', { class: colon ? 'tok-key' : 'tok-string' }, string), colon ?? '')
    } else {
      fragment.append(h('span', { class: 'tok-lit' }, number ?? literal ?? match[0]))
    }
    index = at + match[0].length
  }
  fragment.append(pretty.slice(index))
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
