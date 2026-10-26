/**
 * Repeater : éditer la ligne de départ, les entêtes et le corps, puis renvoyer la requête
 * directement vers l'origine (sans passer par le proxy). Les corps binaires sont édités
 * en base64 pour rester réversibles.
 */

import { api } from '../lib/api'
import { b64decode, b64encode, fromText, isTextual, toText } from '../lib/bytes'
import { formatBytes, formatMs, statusFamily } from '../lib/format'
import type { Flow, HeaderEntry, ReplayRequest, ReplayResponse } from '../types'
import { highlightJson } from './detail'
import { h, icons, mount, svg } from './dom'

interface Draft {
  method: string
  url: string
  headers: string
  body: string
  bodyIsBase64: boolean
  insecureTls: boolean
}

const METHODS = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS', 'TRACE', 'CONNECT']

let draft: Draft | null = null
let result: ReplayResponse | null = null
let error: string | null = null
let busy = false
let root: HTMLElement | null = null
let responseTab: 'body' | 'headers' = 'body'

/** Charge un flux capturé dans l'éditeur. */
export async function openInRepeater(flow: Flow) {
  const request = await api.replayDraft(flow.id)
  acceptDraft(request)
  render()
}

function acceptDraft(request: ReplayRequest) {
  const bytes = b64decode(request.body)
  draft = {
    method: request.method,
    url: request.url,
    headers: request.headers.map(([name, value]) => `${name}: ${value}`).join('\n'),
    body: request.body,
    bodyIsBase64: false,
    insecureTls: request.insecureTls,
  }
  // Corps binaire : on bascule l'éditeur en base64 pour ne pas perdre d'octets.
  if (bytes.length && !isTextual(bytes)) {
    draft.bodyIsBase64 = true
    draft.body = request.body
  }
  result = null
  error = null
  responseTab = 'body'
  if (root) render()
}

export function renderRepeater(target: HTMLElement) {
  root = target
  target.classList.add('repeater-pane')
  render()
}

export function focusRepeaterUrl() {
  const input = root?.querySelector<HTMLInputElement>('.repeater-url')
  input?.focus()
  input?.select()
}

export async function sendDraft() {
  if (!draft || busy) return
  busy = true
  error = null
  render()
  try {
    result = await api.replay(toRequest())
  } catch (e) {
    result = null
    error = e instanceof Error ? e.message : String(e)
  } finally {
    busy = false
    render()
  }
}

/** Convertit l'éditeur en requête envoyable (corps remis en base64). */
function toRequest(): ReplayRequest {
  if (!draft) throw new Error('aucun brouillon')
  const headers: HeaderEntry[] = draft.headers
    .split('\n')
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith('#'))
    .map((line) => {
      const at = line.indexOf(':')
      return at > 0 ? [line.slice(0, at).trim(), line.slice(at + 1).trim()] : [line, '']
    })
  const body = draft.bodyIsBase64 ? draft.body : b64encode(fromText(draft.body))
  return { method: draft.method, url: draft.url, headers, body, insecureTls: draft.insecureTls }
}

function render() {
  if (!root) return
  if (!draft) {
    mount(
      root,
      h(
        'div',
        { class: 'empty' },
        h('div', { class: 'big' }, 'Repeater'),
        h('div', { class: 'label' }, 'sélectionnez une requête puis « Replay »'),
      ),
    )
    return
  }
  const current = draft

  const select = h('select', { class: 'input method-select mono', attrs: { 'aria-label': 'Méthode' } })
  for (const method of METHODS) {
    select.append(h('option', { attrs: { value: method, selected: method === current.method } }, method))
  }
  select.addEventListener('change', () => (current.method = select.value))

  const url = h('input', {
    class: 'input repeater-url mono',
    attrs: { value: current.url, spellcheck: 'false', 'aria-label': 'URL' },
  })
  url.addEventListener('input', () => (current.url = url.value))

  const insecure = h(
    'label',
    { class: 'switch', attrs: { title: 'Accepter un certificat non valide en amont' } },
    h('input', {
      attrs: { type: 'checkbox', checked: current.insecureTls },
      on: { change: (event) => (current.insecureTls = (event.target as HTMLInputElement).checked) },
    }),
    h('span', { class: 'track' }),
    h('span', { class: 'label' }, 'TLS libre'),
  )

  const headers = h('textarea', { class: 'input editor mono', attrs: { spellcheck: 'false', 'aria-label': 'Entêtes' } })
  headers.value = current.headers
  headers.addEventListener('input', () => (current.headers = headers.value))

  const bodyIsBase64 = current.bodyIsBase64
  const body = h('textarea', { class: 'input editor mono', attrs: { spellcheck: 'false', 'aria-label': 'Corps' } })
  if (bodyIsBase64) {
    body.value = current.body
    body.addEventListener('input', () => (current.body = body.value))
  } else {
    const bytes = b64decode(current.body)
    body.value = toText(bytes)
    body.addEventListener('input', () => (current.body = b64encode(fromText(body.value))))
  }

  const request = h(
    'section',
    { class: 'pane-section request' },
    h(
      'div',
      { class: 'section-head' },
      h('span', { class: 'label' }, 'Requête'),
      h('span', { class: 'label-sm' }, 'Ctrl + Entrée'),
      h('span', { class: 'flex-1' }),
      h('span', { class: 'label-sm' }, current.method === 'GET' && !bodyIsBase64 ? 'Corps facultatif' : ''),
    ),
    h(
      'div',
      { class: 'repeater-line' },
      select,
      url,
      insecure,
      h(
        'button',
        { class: 'btn solid', attrs: { disabled: busy }, on: { click: () => void sendDraft() } },
        busy ? 'Envoi…' : 'Envoyer',
        svg(icons.send),
      ),
    ),
    h(
      'div',
      { class: 'repeater-split' },
      h('div', { class: 'field' }, h('span', { class: 'label' }, `Entêtes · ${current.headers.split('\n').filter((l) => l.trim()).length}`), headers),
      h(
        'div',
        { class: 'field' },
        h(
          'span',
          { class: 'label' },
          bodyIsBase64 ? 'Corps (base64)' : `Corps · ${formatBytes(b64decode(current.body).length)}`,
        ),
        body,
      ),
    ),
  )

  mount(root, h('div', { class: 'repeater-grid' }, request, responsePane()))
}

function responsePane(): HTMLElement {
  const head = (extra: Node[] = []) =>
    h('div', { class: 'section-head' }, h('span', { class: 'label' }, 'Réponse'), ...extra)

  if (busy) {
    return h('section', { class: 'pane-section response' }, head(), h('div', { class: 'empty small' }, h('div', { class: 'label' }, 'en attente…')))
  }
  if (error) {
    return h(
      'section',
      { class: 'pane-section response' },
      head([h('span', { class: 'label-sm error-text' }, 'ÉCHEC')]),
      h('div', { class: 'error-box mono' }, error),
    )
  }
  if (!result) {
    return h(
      'section',
      { class: 'pane-section response' },
      head(),
      h(
        'div',
        { class: 'empty small' },
        h('div', { class: 'big' }, 'Ctrl + Entrée'),
        h('div', { class: 'label' }, 'la réponse s’affiche ici'),
      ),
    )
  }

  const tabs = h('div', { class: 'tabs' })
  for (const value of ['body', 'headers'] as const) {
    tabs.append(
      h(
        'button',
        { class: `tab${responseTab === value ? ' on' : ''}`, on: { click: () => { responseTab = value; render() } } },
        value === 'body' ? 'Corps' : 'Entêtes',
      ),
    )
  }

  const view = h('div', { class: 'response-view' })
  if (responseTab === 'headers') {
    const list = h('div', { class: 'headers-list' })
    for (const [name, value] of result.headers) {
      list.append(h('div', { class: 'header-row' }, h('span', { class: 'header-name mono' }, name), h('span', { class: 'header-value mono' }, value)))
    }
    view.append(list)
  } else {
    const bytes = b64decode(result.body)
    const pre = h('pre', { class: 'body-view mono' })
    if (isTextual(bytes)) {
      const text = toText(bytes)
      if (result.kind === 'json') pre.append(highlightJson(text))
      else pre.textContent = text
    } else pre.textContent = `${formatBytes(bytes.length)} binaires — copier ou réenregistrer`
    view.append(pre)
  }

  return h(
    'section',
    { class: 'pane-section response' },
    head([
      h('span', { class: `pill s${statusFamily(result.status)}` }, String(result.status)),
      h('span', { class: 'label-sm' }, `${result.reason} · ${result.httpVersion}`),
      h('span', { class: 'flex-1' }),
      h('span', { class: 'label-sm' }, `${formatBytes(result.size)} · ${formatMs(result.durationMs)}`),
    ]),
    tabs,
    view,
    result.issues.length ? h('div', { class: 'issues' }, ...result.issues.map((issue) => h('div', { class: 'label-sm issue' }, issue))) : null,
  )
}
