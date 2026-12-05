/**
 * scorPROXY — point d'entrée : shell de navigation et vues Trafic, Replay, Réglages.
 * Montage synchrone au chargement du script (aucun import dynamique avant le DOM).
 */

import './styles.css'

// Thème mémorisé (appliqué avant le premier rendu utile).
try {
  document.documentElement.dataset.theme = localStorage.getItem('scorproxy.theme') ?? 'dark'
} catch {
  document.documentElement.dataset.theme = 'dark'
}
import { api, connectEvents } from './lib/api'
import { getProxyState, startDrag, startProxy, stopProxy } from './lib/desktop'
import { applyEvent, dismissToast, replaceFlows, subscribe, state, toast } from './state/store'
import type { ServerEvent } from './types'
import { renderDetail } from './ui/detail'
import { h, icon, icons, mount, type IconNode } from './ui/dom'
import { bindRepeater, focusRepeaterUrl, openInRepeater, renderRepeater, sendDraft } from './ui/repeater'
import { renderSettings } from './ui/settings'
import { splitter } from './ui/split'
import { renderTraffic } from './ui/traffic'

type View = 'traffic' | 'repeater' | 'settings'

const app = document.getElementById('app')
let view: View = (() => {
  const hash = location.hash.replace('#', '')
  return hash === 'repeater' || hash === 'settings' ? (hash as View) : 'traffic'
})()
if (app) {

  const topbar = h('header', { class: 'topbar', attrs: { 'data-tauri-drag-region': '' } })
  // Glissement de la fenêtre au geste sur la barre (hors boutons et champs).
  topbar.addEventListener('pointerdown', (event) => {
    const target = event.target as HTMLElement
    if (event.button !== 0 || target.closest('button, input, select, a')) return
    void startDrag()
  })
  const rail = h('nav', { class: 'rail', attrs: { 'aria-label': 'Navigation' } })
  const content = h('main', { class: 'content' })
  // Alerte en bas à droite : message clair, détail technique, bouton de fermeture.
  const toastTitle = h('div', { class: 'toast-title' })
  const toastDetail = h('div', { class: 'toast-detail' })
  const toastClose = h('button', { class: 'toast-close', attrs: { 'aria-label': 'Fermer', title: 'Fermer' }, on: { click: () => dismissToast() } }, '×')
  const toastBox = h('div', { class: 'toast', attrs: { role: 'alert', 'aria-live': 'assertive' } }, toastClose, toastTitle, toastDetail)
  mount(app, rail, h('div', { class: 'workspace' }, topbar, content), toastBox)

  const connectionLed = h('span', { class: 'led' })
  const connectionLabel = h('span', { class: 'label' })
  const totalLabel = h('span', { class: 'label-sm num' })
  const proxyLed = h('span', { class: 'led' })
  const proxyLabel = h('span', { class: 'label' })
  const clock = h('span', { class: 'label-sm num clock' })

  const proxyToggle = h(
    'button',
    { class: 'btn ghost sm', attrs: { title: 'Démarrer / arrêter le proxy' } },
    icon(icons.power),
    'Proxy',
  )

  mount(
    topbar,
    h('div', { class: 'topbar-brand', attrs: { 'data-tauri-drag-region': '' } }, 'scorPROXY'),
    h('span', { class: 'vrule' }),
    h('div', { class: 'topbar-status' }, connectionLed, connectionLabel),
    h('span', { class: 'flex-1', attrs: { 'data-tauri-drag-region': '' } }),
    h('div', { class: 'topbar-status' }, proxyLed, proxyLabel, proxyToggle, totalLabel, clock),
  )

  const items: Array<{ id: View; label: string; icon: IconNode }> = [
    { id: 'traffic', label: 'Trafic', icon: icons.activity },
    { id: 'repeater', label: 'Replay', icon: icons.replay },
    { id: 'settings', label: 'Réglages', icon: icons.shield },
  ]
  for (const item of items) {
    rail.append(
      h(
        'button',
        {
          class: `rail-item${item.id === view ? ' on' : ''}`,
          attrs: { 'data-view': item.id, title: item.label, 'aria-label': item.label },
          on: { click: () => switchView(item.id) },
        },
        icon(item.icon, 18),
        h('span', { class: 'rail-label' }, item.label),
      ),
    )
  }

  function switchView(next: View) {
    view = next
    for (const item of rail.querySelectorAll<HTMLElement>('.rail-item')) {
      item.classList.toggle('on', item.dataset.view === next)
    }
    drawView()
  }

  // Trafic : journal en haut (toute la largeur), inspecteur en bas, hauteur réglable.
  const trafficLog = h('section', { class: 'pane pane-traffic' })
  const trafficInspect = h('section', { class: 'pane pane-detail' })
  const trafficStack = splitter({ at: 'traffic', axis: 'y', className: 'stack', min: 120, initial: Math.round(window.innerHeight * 0.42) })
  trafficStack.paint(trafficLog, trafficInspect)
  const trafficBody = h('main', { class: 'content traffic' })
  mount(trafficBody, trafficStack)
  renderTraffic(trafficLog)
  // Un rejeu ouvre l'onglet puis bascule sur la vue Replay : le changement de vue ne doit
  // pas dépendre du chargement, sinon une erreur laisse l'utilisateur sur Trafic, sans rien.
  renderDetail(trafficInspect, (flow) => {
    switchView('repeater')
    openInRepeater(flow).catch((e) => toast(`Replay indisponible : ${String(e)}`, 'error'))
  })

  const repeaterBody = h('main', { class: 'content repeater' })
  bindRepeater(drawView)
  const settingsBody = h('main', { class: 'content settings' })
  const bodies: Record<View, HTMLElement> = { traffic: trafficBody, repeater: repeaterBody, settings: settingsBody }

  function drawView() {
    // Une seule vue montée à la fois, les autres détachées (leur état conservé) : revenir
    // sur Trafic retrouve le même journal rempli, la même sélection, les mêmes largeurs.
    const current = bodies[view]
    if (content.firstElementChild !== current) mount(content, current)
    if (view === 'repeater') {
      // Le repeater se redessine lui-même (chargement de flux, envoi) ; ici, on ne monte
      // que la vue à sa première apparition. Chaque appel de `drawView` positionnait le
      // curseur dans le champ URL, même pendant un envoi.
      if (!repeaterBody.dataset.bound) {
        repeaterBody.dataset.bound = '1'
        renderRepeater(repeaterBody)
        window.setTimeout(focusRepeaterUrl, 30)
      }
    } else if (view === 'settings') {
      void renderSettings(settingsBody)
    }
  }

  subscribe((s) => {
    totalLabel.textContent = `${s.flows.length} flux`
    // Le journal est monté une fois : les mises à jour d'état doivent le redessiner.
    content.querySelector<HTMLElement>('.traffic-pane')?.dispatchEvent(new CustomEvent('scorproxy:refresh'))
    toastTitle.textContent = s.toast?.text ?? ''
    toastDetail.textContent = s.toast?.detail ?? ''
    toastDetail.hidden = !s.toast?.detail
    toastBox.className = s.toast ? `toast visible ${s.toast.tone}` : 'toast'
  })

  async function refreshProxy() {
    // `getProxyState` interroge Tauri (withGlobalTauri) ; sans réponse, l'interface tourne
    // dans un navigateur : le pilotage du proxy n'est pas disponible.
    const proxy = await getProxyState()
    if (!proxy) {
      proxyLed.className = 'led'
      proxyLabel.textContent = 'Mode navigateur'
      proxyToggle.hidden = true
      return
    }
    proxyToggle.hidden = false
    proxyToggle.setAttribute('title', proxy.running ? `Arrêter le proxy (${proxy.listen})` : `Démarrer le proxy (${proxy.listen})`)
    proxyLed.className = `led ${proxy.running ? 'ok' : 'bad'}`
    proxyLabel.textContent = proxy.running ? `Proxy ${proxy.listen}` : 'Proxy arrêté'
  }

  // Chaque tentative de démarrage doit produire une trace visible (succès ou erreur).
  proxyToggle.addEventListener('click', async () => {
    proxyToggle.disabled = true
    try {
      const proxy = await getProxyState()
      if (!proxy) {
        toastTitle.textContent = 'Pilotage du proxy indisponible (mode navigateur)'
        toastBox.className = 'toast visible error'
        return
      }
      const next = proxy.running ? await stopProxy() : await startProxy()
      toastTitle.textContent = next.running ? `Proxy à l’écoute sur ${next.listen}` : 'Proxy arrêté'
      toastBox.className = 'toast visible'
    } catch (error) {
      toastTitle.textContent = 'Changement d’état du proxy impossible'
      toastDetail.textContent = String(error)
      toastDetail.hidden = false
      toastBox.className = 'toast visible error'
    } finally {
      proxyToggle.disabled = false
      await refreshProxy()
    }
  })

  // Le flux de capture est indépendant du pilotage : il ne doit jamais échouer en silence.
  // Le flux de capture signale chaque échec (origine, réseau) au lieu de rester muet.
  connectEvents(
    (event: ServerEvent) => applyEvent(event),
    (connection, detail) => {
      connectionLed.className = `led ${connection === 'connected' ? 'ok' : connection === 'connecting' ? 'warn' : 'bad'}`
      connectionLabel.textContent =
        connection === 'connected'
          ? 'Capture active'
          : connection === 'connecting'
            ? 'Connexion'
            : `Hors ligne${detail ? ` — ${detail}` : ''}`
      if (connection === 'connected') void refreshProxy()
    },
  )
  connectionLabel.setAttribute('title', `origine ${location.origin}`)

  window.addEventListener('keydown', (event) => {
    const meta = event.metaKey || event.ctrlKey
    if (!meta) return
    const key = event.key.toLowerCase()
    if (key === 'r') {
      event.preventDefault()
      const id = state.selected
      if (id == null) return
      switchView('repeater')
      void api
        .flow(id)
        .then((flow) => openInRepeater(flow))
        .catch((e) => toast(`Replay indisponible : ${String(e)}`, 'error'))
    } else if (event.key === 'Enter' && view === 'repeater') {
      event.preventDefault()
      void sendDraft()
    } else if (key === 'k') {
      event.preventDefault()
      content.querySelector<HTMLInputElement>('.traffic-filter')?.focus()
    } else if (event.key === 'Escape') {
      if (view === 'traffic') state.selected = null
    }
  })

  // Au retour de veille, l'instantané peut être périmé : on recharge la liste du journal.
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState !== 'visible') return
    void api.flows().then(replaceFlows).catch(() => {})
  })

  window.setInterval(() => {
    const now = new Date()
    const pad = (value: number) => String(value).padStart(2, '0')
    clock.textContent = `${pad(now.getHours())}:${pad(now.getMinutes())}:${pad(now.getSeconds())}`
  }, 1000)

  // Diagnostic de démarrage : sans Tauri, l'interface reste utilisable en lecture (navigateur
  // en développement), mais le pilotage du proxy est indisponible.
  void getProxyState().then((proxy) => {
    if (!proxy) console.info('[scorproxy] interface hors application de bureau : pilotage indisponible')
  })

  // Rapport à l'application (fichier de diagnostic) : URL, origine, état du pont et accès
  // à l'API. Utile quand l'interface s'affiche mais ne reçoit aucun événement.
  void (async () => {
    const report: Record<string, unknown> = {
      origin: location.origin,
      href: location.href.slice(0, 200),
      tauri: typeof (window as unknown as { __TAURI__?: unknown }).__TAURI__,
      internals: typeof (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__,
    }
    try {
      report.health = (await fetch('/api/health')).status
    } catch (error) {
      report.health = `ERR ${error}`
    }
    try {
      await fetch('scorproxy-inspect://log', { method: 'POST', body: JSON.stringify(report) })
    } catch {
      // Hors Tauri : le protocole n'existe pas, rien à signaler.
    }
  })()

  void (async () => {
    try {
      replaceFlows(await api.flows())
    } catch {
      // Le WebSocket rejouera l'instantané dès la connexion.
    }
    await refreshProxy()
    drawView()
  })()


}
