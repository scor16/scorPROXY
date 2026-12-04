/**
 * Repeater : éditer la ligne de départ, les entêtes et le corps, puis renvoyer la requête
 * directement vers l'origine (sans passer par le proxy). Deux volets côte à côte (requête à
 * gauche, réponse à droite) séparés par une poignée. Le rendu et l'édition passent par le
 * composant partagé `message.ts`, comme l'inspecteur du trafic.
 */

import { api } from '../lib/api'
import { b64decode, b64encode, fromText, isTextual, toText } from '../lib/bytes'
import { formatBytes, formatMs, statusFamily } from '../lib/format'
import { toast } from '../state/store'
import type { Flow, HeaderEntry, ReplayRequest, ReplayResponse } from '../types'
import { h, icon, icons, mount } from './dom'
import { MessageEditor, MessageView, modeFor, parseMessage, type MessageParts } from './message'
import { splitter } from './split'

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
/** Vue montée par l'application : demander un nouveau rendu passe par elle. */
let redraw: (() => void) | null = null

/** Branche le repeater sur la vue active (l'application fournit son redessin). */
export function bindRepeater(draw: () => void) {
  redraw = draw
}

function paint() {
  if (redraw) redraw()
  else if (root) render()
}

/** Charge un flux capturé dans l'éditeur. */
let loadedFlow: number | null = null

export async function openInRepeater(flow: Flow) {
  // Même flux déjà chargé : le brouillon édité reste tel quel (retour dans la vue inclus).
  if (loadedFlow === flow.id && draft) return
  try {
    acceptDraft(await api.replayDraft(flow.id))
    loadedFlow = flow.id
  } catch (e) {
    toast(`Replay indisponible : ${e instanceof Error ? e.message : String(e)}`, 'error')
  }
}

function acceptDraft(request: ReplayRequest) {
  const bytes = b64decode(request.body)
  draft = {
    method: request.method,
    url: request.url,
    headers: request.headers.map(([name, value]) => `${name}: ${value}`).join('\n'),
    body: request.body,
    // Corps binaire : l'éditeur passe en base64 pour ne pas perdre d'octets.
    bodyIsBase64: bytes.length > 0 && !isTextual(bytes),
    insecureTls: request.insecureTls,
  }
  requestEditor = null
  responseView = null
  result = null
  error = null
  busy = false
  paint()
}

export function renderRepeater(target: HTMLElement) {
  // Nouveau montage : un envoi interrompu (vue quittée pendant la requête) ne doit pas
  // laisser le bouton désactivé pour toujours.
  busy = false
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
  paint()
  try {
    result = await api.replay(toRequest())
  } catch (e) {
    result = null
    error = e instanceof Error ? e.message : String(e)
  } finally {
    busy = false
    // Seul le volet de réponse est remplacé : remonter la requête détruirait l'éditeur et
    // l'écoute du bouton Envoyer pendant l'envoi.
    paintResponse()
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
      // Chaque entête doit avoir « nom: valeur » : une ligne libre (corps collé par erreur
      // dans le champ des entêtes) est écartée, elle n'a pas sa place sur le fil.
      return at > 0 ? ([line.slice(0, at).trim(), line.slice(at + 1).trim()] as HeaderEntry) : null
    })
    .filter((header): header is HeaderEntry => header != null)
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
        h('div', { class: 'big' }, 'Replay'),
        h('div', { class: 'label' }, 'sélectionnez une requête puis « Replay »'),
      ),
    )
    return
  }
  responseSlot = h('div', { class: 'response-slot' })
  responseSlot.append(responsePane())
  const grid = splitter({ at: 'repeater', axis: 'x', className: 'repeater-grid' })
  grid.paint(requestPane(draft), responseSlot)
  mount(root, grid)
}

/** Redessine la réponse seule : la requête et son bouton Envoyer restent en place. */
export function paintResponse() {
  if (!responseSlot || !draft) return
  responseView = null
  responseSlot.replaceChildren(responsePane())
}

/* ---------------------------------- requête -------------------------------- */

/** Éditeur : l'objet n'est reconstruit qu'au chargement et à l'envoi ; taper ne redessine rien. */
function requestPane(current: Draft): HTMLElement {
  const select = h('select', { class: 'input method-select mono', attrs: { 'aria-label': 'Méthode' } })
  for (const method of METHODS) {
    select.append(h('option', { attrs: { value: method, selected: method === current.method } }, method))
  }
  select.addEventListener('change', () => (current.method = select.value))

  const url = h('input', {
    class: 'input repeater-url mono',
    attrs: { value: current.url, spellcheck: 'false', 'aria-label': 'URL', title: 'URL absolue envoyée à l’origine' },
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
  )

  requestEditor ??= MessageEditor({
    label: 'Request',
    value: messageText(current),
    kind: current.bodyIsBase64 ? 'binary' : textKind(current.body),
    binary: current.bodyIsBase64,
    onInput: (text) => storeDraft(current, text),
  })
  const editor = requestEditor
  return h(
    'section',
    { class: 'pane-section request' },
    h(
      'div',
      { class: 'repeater-line' },
      select,
      url,
      insecure,
      h('span', { class: 'flex-1' }),
      h('span', { class: 'label-sm' }, 'Ctrl + Entrée'),
      h(
        'button',
        { class: 'btn solid', attrs: { disabled: busy, title: 'Envoyer la requête' }, on: { click: () => void sendDraft() } },
        busy ? 'Envoi…' : 'Envoyer',
        icon(icons.send),
      ),
    ),
    h('div', { class: 'pane-scroll' }, editor),
  )
}

/** Dernier éditeur de requête monté : le redessin le replace tel quel (curseur conservé). */
let requestEditor: HTMLElement | null = null

/** Texte de l'éditeur : ligne de départ, entêtes saisis, corps (texte ou base64). */
function messageText(current: Draft): string {
  const headers = current.headers.split('\n').filter((line) => line.trim())
  const body = current.bodyIsBase64 ? current.body : toText(b64decode(current.body))
  return [`${current.method} ${pathOf(current.url)} HTTP/1.1`, ...headers, '', body].join('\n')
}

/** Réécrit le brouillon depuis le texte édité (la ligne de départ fixe méthode et cible). */
function storeDraft(current: Draft, text: string) {
  const parts = parseMessage(text)
  const [method, target] = parts.start.trim().split(/\s+/)
  if (method && METHODS.includes(method.toUpperCase())) current.method = method.toUpperCase()
  if (target) current.url = absolute(current.url, target)
  current.headers = parts.headers.map(([name, value]) => `${name}: ${value}`).join('\n')
  current.body = current.bodyIsBase64 ? parts.body : b64encode(fromText(parts.body))
}

function pathOf(url: string): string {
  try {
    const parsed = new URL(url)
    return `${parsed.pathname}${parsed.search}`
  } catch {
    return url
  }
}

/** Cible relative → URL absolue sur l'origine du brouillon (cible absolue conservée). */
function absolute(base: string, target: string): string {
  if (/^[a-z][a-z0-9+.-]*:\/\//i.test(target)) return target
  try {
    return new URL(target, base).toString()
  } catch {
    return base
  }
}

function textKind(body: string): MessageParts['kind'] {
  const head = toText(b64decode(body)).trimStart()[0]
  return head === '{' || head === '[' ? 'json' : 'text'
}

/* ---------------------------------- réponse -------------------------------- */

let responseView: HTMLElement | null = null
/** Emplacement du volet de réponse dans la grille (remplacé sur place à chaque envoi). */
let responseSlot: HTMLElement | null = null

function responsePane(): HTMLElement {
  // Même levier : la réponse déjà affichée est réutilisée pendant les redessins.
  if (responseView && !busy && !error) return responseView
  if (busy) {
    return h('section', { class: 'pane-section response' }, statusHead(), h('div', { class: 'empty small' }, h('div', { class: 'label' }, 'en attente…')))
  }
  if (error) {
    return h('section', { class: 'pane-section response' }, statusHead(), h('div', { class: 'error-box mono' }, error))
  }
  if (!result) {
    return h(
      'section',
      { class: 'pane-section response' },
      statusHead(),
      h('div', { class: 'empty small' }, h('div', { class: 'big' }, 'Ctrl + Entrée'), h('div', { class: 'label' }, 'la réponse s’affiche ici')),
    )
  }
  const parts = responseParts(result)
  return h(
    'section',
    { class: 'pane-section response' },
    statusHead(result),
    h('div', { class: 'pane-scroll' }, MessageView(parts, modeFor(parts))),
  )
}

function statusHead(response?: ReplayResponse): HTMLElement {
  const extra: Node[] = []
  if (response) {
    extra.push(
      h('span', { class: `pill s${statusFamily(response.status)}` }, String(response.status)),
      h('span', { class: 'label-sm' }, response.reason || '—'),
      h('span', { class: 'flex-1' }),
      h('span', { class: 'label-sm' }, `${formatBytes(response.size)} · ${formatMs(response.durationMs)}`),
      h(
        'button',
        {
          class: 'btn ghost sm',
          attrs: { title: 'Copier la réponse entière' },
          on: {
            click: () => {
              const text = [response.statusLine, ...response.headers.map(([n, v]) => `${n}: ${v}`), '', toText(b64decode(response.body))].join('\n')
              navigator.clipboard.writeText(text).then(
                () => toast('Réponse copiée'),
                (e) => toast(String(e), 'error'),
              )
            },
          },
        },
        icon(icons.copy),
      ),
    )
  }
  return h('div', { class: 'repeater-line compact' }, h('span', { class: 'label' }, 'Response'), ...extra)
}

function responseParts(response: ReplayResponse): MessageParts {
  const bytes = b64decode(response.body)
  const textual = isTextual(bytes)
  return {
    start: response.statusLine,
    headers: response.headers,
    body: textual ? toText(bytes) : hexPreview(bytes),
    kind: response.kind,
    binary: !textual,
  }
}

/** Corps binaire : aperçu hexadécimal (16 octets par ligne, décalage inclus). */
function hexPreview(bytes: Uint8Array): string {
  const lines: string[] = []
  for (let offset = 0; offset < Math.min(bytes.length, 4096); offset += 16) {
    const slice = bytes.subarray(offset, offset + 16)
    const hex = Array.from(slice, (b) => b.toString(16).padStart(2, '0')).join(' ')
    const ascii = Array.from(slice, (b) => (b >= 0x20 && b < 0x7f ? String.fromCharCode(b) : '.')).join('')
    lines.push(`${offset.toString(16).padStart(6, '0')}  ${hex.padEnd(47)}  ${ascii}`)
  }
  return lines.join('\n')
}
