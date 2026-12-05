/**
 * Repeater à onglets, à la manière de Caido : chaque flux rejoué ouvre son propre onglet
 * (requête à gauche, réponse à droite, poignée réglable), et l'onglet existant est réactivé
 * s'il a déjà été ouvert. Chaque onglet garde son brouillon, sa réponse et ses modifications,
 * indépendamment des autres et des changements de vue.
 *
 * Le rendu et l'édition passent par le composant partagé `message.ts`, comme l'inspecteur.
 */

import { api } from '../lib/api'
import { b64decode, b64encode, fromText, isTextual, toText } from '../lib/bytes'
import { formatBytes, formatMs, statusFamily } from '../lib/format'
import { toast } from '../state/store'
import type { Flow, HeaderEntry, ReplayRequest, ReplayResponse } from '../types'
import { h, icon, icons } from './dom'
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

/** Un onglet : un flux, son brouillon éditable et sa dernière réponse. */
interface ReplayTab {
  /** Identifiant du flux d'origine (clé d'unicité). */
  flowId: number
  /** Étiquette de l'onglet (`GET /chemin`). */
  title: string
  draft: Draft
  result: ReplayResponse | null
  error: string | null
  busy: boolean
}

const METHODS = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS', 'TRACE', 'CONNECT']

/**
 * Onglets conservés en local (`localStorage`), comme le « projet » de Caido : ils survivent
 * au rechargement de l'interface et au redémarrage de l'application.
 */
const STORAGE = 'scorproxy.replay.tabs'

function loadTabs(): { tabs: ReplayTab[]; active: number | null } {
  try {
    const raw = JSON.parse(localStorage.getItem(STORAGE) ?? '{}') as { tabs?: ReplayTab[]; active?: number | null }
    const saved = Array.isArray(raw.tabs) ? raw.tabs : []
    // Les onglets repartent sans état d'envoi : une requête interrompue n'est pas rejouée.
    const tabs = saved
      .filter((tab) => tab && typeof tab.flowId === 'number' && tab.draft)
      .map((tab) => ({ ...tab, busy: false, error: null }))
    return { tabs, active: tabs.some((tab) => tab.flowId === raw.active) ? (raw.active ?? null) : (tabs[0]?.flowId ?? null) }
  } catch {
    return { tabs: [], active: null }
  }
}

function saveTabs() {
  try {
    localStorage.setItem(STORAGE, JSON.stringify({ tabs, active }))
  } catch {
    // Stockage plein ou absent : les onglets restent valables pour la session.
  }
}

const restored = loadTabs()
let tabs: ReplayTab[] = restored.tabs
let active: number | null = restored.active
let root: HTMLElement | null = null
/** Vue montée par l'application : demander un nouveau rendu passe par elle. */
let redraw: (() => void) | null = null

/** Branche le repeater sur la vue active (l'application fournit son redessin). */
export function bindRepeater(draw: () => void) {
  redraw = draw
}

function repaint() {
  saveTabs()
  if (redraw) redraw()
  else if (root) render()
}

function currentTab(): ReplayTab | null {
  return tabs.find((tab) => tab.flowId === active) ?? null
}

/**
 * Ouvre (ou réactive) l'onglet d'un flux capturé. Le brouillon est lu depuis le journal à
 * chaque ouverture : le contenu affiché est toujours celui du flux demandé.
 */
export async function openInRepeater(flow: Flow): Promise<void> {
  const existing = tabs.find((tab) => tab.flowId === flow.id)
  if (existing) {
    // Onglet déjà ouvert : réactivé, avec son brouillon conservé.
    active = existing.flowId
    repaint()
    window.setTimeout(focusUrl, 30)
    return
  }
  console.info(`[replay] nouvel onglet ${flow.id} ${flow.method} ${flow.target}`)
  try {
    const request = await api.replayDraft(flow.id)
    const bytes = b64decode(request.body)
    const tab: ReplayTab = {
      flowId: flow.id,
      title: `${flow.method} ${flow.target || '/'}`,
      draft: {
        method: request.method,
        url: request.url,
        headers: request.headers.map(([name, value]) => `${name}: ${value}`).join('\n'),
        body: request.body,
        // Corps binaire : l'éditeur passe en base64 pour ne pas perdre d'octets.
        bodyIsBase64: bytes.length > 0 && !isTextual(bytes),
        insecureTls: request.insecureTls,
      },
      result: null,
      error: null,
      busy: false,
    }
    tabs.push(tab)
    active = tab.flowId
    repaint()
    window.setTimeout(focusUrl, 30)
  } catch (e) {
    toast('Replay indisponible', 'error', e instanceof Error ? e.message : String(e))
  }
}

/** Ferme un onglet ; l'onglet voisin de droite, sinon de gauche, devient actif. */
function closeTab(flowId: number) {
  const at = tabs.findIndex((tab) => tab.flowId === flowId)
  tabs = tabs.filter((tab) => tab.flowId !== flowId)
  if (active === flowId) active = tabs.length ? tabs[Math.min(at, tabs.length - 1)].flowId : null
  repaint()
}

export function renderRepeater(target: HTMLElement) {
  root = target
  target.classList.add('repeater-pane')
  render()
}

/** Affiche l'état des onglets dans la console de développement (Ctrl+Alt+I). */
export function debugTabs() {
  console.info('[replay]', tabs.map((t) => `${t.flowId} ${t.title}`), 'actif', active)
}

/** Nombre d'onglets ouverts (diagnostic, Réglages). */
export function openTabCount(): number {
  return tabs.length
}

/** Place le curseur dans le champ URL de l'onglet actif. */
export function focusRepeaterUrl() {
  focusUrl()
}

function focusUrl() {
  root?.querySelector<HTMLInputElement>('.repeater-tab-pane:not([hidden]) .repeater-url')?.focus()
}

/** Envoie la requête de l'onglet actif (bouton Envoyer, Ctrl + Entrée). */
export async function sendDraft() {
  const tab = currentTab()
  if (!tab || tab.busy) return
  await send(tab)
  // L'onglet a été remonté : le panneau référencé n'est plus dans le document.
  repaint()
}

/** Envoie la requête d'un onglet ; l'affichage suit `busy`, puis la réponse. */
async function send(tab: ReplayTab) {
  tab.busy = true
  tab.error = null
  repaint()
  try {
    tab.result = await api.replay(toRequest(tab.draft))
  } catch (e) {
    tab.result = null
    tab.error = e instanceof Error ? e.message : String(e)
    toast('Envoi du replay impossible', 'error', tab.error)
  } finally {
    tab.busy = false
    repaint()
  }
}

/* -------------------------------- structure -------------------------------- */

/** Regroupe des nœuds en un fragment (remplacement direct du contenu du repeater). */
function fragmentOf(...nodes: Node[]): DocumentFragment {
  const fragment = document.createDocumentFragment()
  for (const node of nodes) fragment.append(node)
  return fragment
}

function render() {
  if (!root) return
  const diagnostic = h(
    'div',
    { class: 'replay-diagnostics' },
    `${tabs.length} onglet${tabs.length > 1 ? 's' : ''} · actif ${active ?? '—'} · racine ${root.isConnected ? 'montée' : 'DÉTACHÉE'} · onglet ${currentTab() ? 'trouvé' : 'introuvable'}`,
  )
  if (!tabs.length) {
    root.replaceChildren(
      diagnostic,
      h(
        'div',
        { class: 'empty' },
        h('div', { class: 'big' }, 'Replay'),
        h('div', { class: 'label' }, 'sélectionnez une requête puis « Replay »'),
      ),
    )
    return
  }
  const bar = h('div', { class: 'replay-tabs', attrs: { role: 'tablist' } })
  for (const tab of tabs) {
    bar.append(
      h(
        'div',
        {
          class: `replay-tab${tab.flowId === active ? ' on' : ''}`,
          attrs: { role: 'tab', tabindex: '0', 'aria-selected': String(tab.flowId === active), title: tab.title },
          on: {
            click: () => {
              active = tab.flowId
              repaint()
            },
            keydown: (event) => {
              if ((event as KeyboardEvent).key === 'Enter') {
                active = tab.flowId
                repaint()
              }
            },
          },
        },
        h('span', { class: 'replay-tab-label truncate' }, tab.title),
        h(
          'button',
          {
            class: 'replay-tab-close',
            attrs: { title: 'Fermer l’onglet', 'aria-label': `Fermer ${tab.title}` },
            on: {
              click: (event) => {
                event.stopPropagation()
                closeTab(tab.flowId)
              },
            },
          },
          '×',
        ),
      ),
    )
  }
  bar.append(
    h(
      'button',
      {
        class: 'btn ghost sm replay-tab-clear',
        attrs: { title: 'Fermer tous les onglets' },
        on: {
          click: () => {
            tabs = []
            active = null
            repaint()
          },
        },
      },
      'Fermer tout',
    ),
  )
  const host = h('div', { class: 'replay-tab-host' })
  const tab = currentTab()
  if (!tab) {
    // Aucun onglet actif valide : l'état est incohérent, on le signale plutôt qu'un vide.
    host.append(h('div', { class: 'empty' }, h('div', { class: 'label' }, 'aucun onglet actif')))
  } else {
    host.append(h('div', { class: 'replay-tab-pane' }, tabBody(tab)))
  }
  root.replaceChildren(fragmentOf(diagnostic, bar, host))
}

/** Contenu d'un onglet : barre de requête, éditeur, volet de réponse, séparateur réglable. */
function tabBody(tab: ReplayTab): HTMLElement {
  try {
    const grid = splitter({ at: 'repeater', axis: 'x', className: 'repeater-grid' })
    grid.paint(requestPane(tab), responsePane(tab))
    return grid
  } catch (e) {
    // Une erreur de rendu ne doit pas laisser un onglet vide sans explication.
    return h(
      'div',
      { class: 'empty' },
      h('div', { class: 'big' }, 'Rendu impossible'),
      h('div', { class: 'label' }, e instanceof Error ? e.message : String(e)),
    )
  }
}

/* ---------------------------------- requête -------------------------------- */

function requestPane(tab: ReplayTab): HTMLElement {
  const current = tab.draft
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

  // Éditeur propre à l'onglet : son texte ne dépend que de ce brouillon.
  const editor = MessageEditor({
    label: 'Request',
    value: messageText(current),
    kind: current.bodyIsBase64 ? 'binary' : textKind(current.body),
    binary: current.bodyIsBase64,
    onInput: (value) => storeDraft(current, value),
  })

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
        {
          class: 'btn solid',
          attrs: { disabled: tab.busy, title: 'Envoyer la requête' },
          on: { click: () => void send(tab) },
        },
        tab.busy ? 'Envoi…' : 'Envoyer',
        icon(icons.send),
      ),
    ),
    h('div', { class: 'pane-scroll' }, editor),
  )
}

/** Texte de l'éditeur : ligne de départ, entêtes, ligne vide, corps. */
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

/** Convertit un brouillon en requête envoyable (corps remis en base64). */
function toRequest(draft: Draft): ReplayRequest {
  const headers: HeaderEntry[] = draft.headers
    .split('\n')
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith('#'))
    .map((line) => {
      const at = line.indexOf(':')
      // Une ligne libre n'a pas sa place sur le fil.
      return at > 0 ? ([line.slice(0, at).trim(), line.slice(at + 1).trim()] as HeaderEntry) : null
    })
    .filter((header): header is HeaderEntry => header != null)
  const body = draft.bodyIsBase64 ? draft.body : b64encode(fromText(draft.body))
  return { method: draft.method, url: draft.url, headers, body, insecureTls: draft.insecureTls }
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

function responsePane(tab: ReplayTab): HTMLElement {
  if (tab.busy) {
    return h('section', { class: 'pane-section response' }, statusHead(), h('div', { class: 'empty small' }, h('div', { class: 'label' }, 'en attente…')))
  }
  if (tab.error) {
    return h('section', { class: 'pane-section response' }, statusHead(), h('div', { class: 'error-box mono' }, tab.error))
  }
  if (!tab.result) {
    return h(
      'section',
      { class: 'pane-section response' },
      statusHead(),
      h('div', { class: 'empty small' }, h('div', { class: 'big' }, 'Ctrl + Entrée'), h('div', { class: 'label' }, 'la réponse s’affiche ici')),
    )
  }
  const parts = responseParts(tab.result)
  return h(
    'section',
    { class: 'pane-section response' },
    statusHead(tab.result),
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
