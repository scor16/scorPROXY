/**
 * Réglages : état du proxy (Tauri), CA à installer pour le HTTPS, thème. Hors de
 * l'application de bureau (navigateur), le panneau affiche uniquement l'état de l'API.
 */

import { diagnostics } from '../lib/api'
import { getProxyState, installCa, openCaFolder, startProxy, stopProxy, type ProxyState } from '../lib/desktop'
import { toast } from '../state/store'
import { h, mount } from './dom'

let root: HTMLElement | null = null
let proxy: ProxyState | null = null

export async function renderSettings(target: HTMLElement) {
  root = target
  target.classList.add('settings-pane')
  await refresh()
}

async function refresh() {
  proxy = await getProxyState()
  if (!root) return
  if (proxy == null) {
    mount(root, noteBrowserOnly())
    return
  }
  draw()
}

function draw() {
  if (!root) return
  const state = proxy
  const running = state?.running ?? false
  mount(
    root,
    hero(running),
    section('01 / PROXY D’INTERCEPTION', [
      row('État', [toggle(running)]),
      row('Écoute', [mono(state?.listen ?? '127.0.0.1:8080'), h('span', { class: 'label-sm muted' }, 'HTTP et HTTPS (CONNECT)')]),
      state && !state.running && state.caError
        ? row('Diagnostic', [h('span', { class: 'setting-note error-text' }, state.caError)])
        : null,
    ]),
    section('02 / CERTIFICAT DE L’AUTORITÉ', [
      row('État', [
        h('span', { class: `led ${state?.caTrusted ? 'ok' : 'warn'}` }),
        h('span', { class: 'label' }, state?.caTrusted ? 'Installée et approuvée' : 'Non approuvée'),
        h('span', { class: 'flex-1' }),
        h(
          'button',
          {
            class: 'btn sm solid',
            attrs: { disabled: !state?.desktop },
            on: {
              click: async (event) => {
                const button = event.currentTarget as HTMLButtonElement
                button.disabled = true
                try {
                  toast(await installCa())
                } catch (error) {
                  toast(String(error), 'error')
                } finally {
                  await refresh()
                }
              },
            },
          },
          'Installer',
        ),
      ]),
      row('Fichier', [mono(state?.caCertPath ?? '—', true)]),
      row('Dossier', [
        h(
          'button',
          {
            class: 'btn sm',
            attrs: { disabled: !state?.desktop },
            on: { click: () => void openCaFolder().catch((e) => toast(String(e), 'error')) },
          },
          'Afficher dans le Finder',
        ),
        h('span', { class: 'label-sm muted' }, 'ou déposez vos propres PEM, puis redémarrez le proxy'),
      ]),
      row('Détail', [h('span', { class: 'setting-note' }, state?.caError ?? state?.caMessage ?? 'CA non chargée')]),
    ]),
    section('03 / DIAGNOSTIC', [
      row('Interface', [mono(state?.webviewUrl || location.href, true)]),
      row('Origine', [mono(location.origin)]),
      row(
        'Transport',
        [
          h(
            'pre',
            { class: 'diag-log mono' },
            [`origine ${location.origin}`, ...diagnostics.slice(-8)].join('\n'),
          ),
        ],
      ),
    ]),
    section('04 / THÈME', [
      row('Apparence', [
        themeButton('dark', 'Sombre'),
        themeButton('light', 'Clair'),
      ]),
      row('Accent', [h('span', { class: 'setting-note' }, 'Le blanc est l’accent unique ; la couleur sert au statut HTTP et aux erreurs.')]),
    ]),
    footer(state),
  )
}

function hero(running: boolean): HTMLElement {
  return h(
    'div',
    { class: 'settings-hero' },
    h('div', { class: 'hero-index label' }, '00 / CONFIG'),
    h('div', { class: 'hero-word' }, 'RÉGLAGES'),
    h(
      'div',
      { class: 'hero-side' },
      h('div', { class: 'hero-line' }, h('span', { class: `led ${running ? 'ok' : 'bad'}` }), h('span', { class: 'label' }, running ? 'Proxy actif' : 'Proxy arrêté')),
      proxy ? h('div', { class: 'hero-line' }, h('span', { class: 'label' }, `v${proxy.version}`)) : null,
    ),
  )
}

function section(title: string, rows: Array<HTMLElement | null>): HTMLElement {
  return h(
    'section',
    { class: 'setting-section' },
    h('div', { class: 'section-index' }, title),
    ...rows.filter((rowEl): rowEl is HTMLElement => rowEl != null),
  )
}

function row(label: string, content: Array<Node | string | null>): HTMLElement {
  return h(
    'div',
    { class: 'setting-row' },
    h('div', { class: 'setting-label label' }, label),
    h('div', { class: 'setting-content' }, ...content),
  )
}

function mono(text: string, wrap = false): HTMLElement {
  return h('span', { class: `mono setting-value${wrap ? ' wrap' : ''}` }, text)
}

function toggle(running: boolean): HTMLElement {
  const input = h('input', { attrs: { type: 'checkbox', checked: running } })
  input.addEventListener('change', async () => {
    input.disabled = true
    try {
      proxy = input.checked ? await startProxy() : await stopProxy()
      toast(input.checked ? `Proxy à l’écoute sur ${proxy.listen}` : 'Proxy arrêté')
    } catch (error) {
      input.checked = !input.checked
      toast(String(error), 'error')
    } finally {
      input.disabled = false
      draw()
    }
  })
  return h(
    'label',
    { class: 'switch' },
    input,
    h('span', { class: 'track' }),
    h('span', { class: 'label' }, running ? 'En service' : 'Arrêté'),
  )
}

function themeButton(theme: 'dark' | 'light', label: string): HTMLElement {
  const current = document.documentElement.dataset.theme ?? 'dark'
  return h(
    'button',
    {
      class: `btn sm${current === theme ? ' solid' : ''}`,
      on: {
        click: () => {
          document.documentElement.dataset.theme = theme
          localStorage.setItem('scorproxy.theme', theme)
          draw()
        },
      },
    },
    label,
  )
}

/** Carte discrète pour le mode navigateur (dev Vite hors Tauri). */
export function noteBrowserOnly(): HTMLElement {
  return h(
    'section',
    { class: 'setting-section' },
    h('div', { class: 'section-index' }, 'MODE NAVIGATEUR'),
    row('Proxy', [h('span', { class: 'setting-note' }, 'Le démarrage du proxy et la CA sont disponibles dans l’application de bureau.')]),
  )
}

function footer(state: ProxyState | null): HTMLElement {
  return h(
    'div',
    { class: 'settings-footer' },
    h('span', { class: 'label-sm' }, `SCORPROXY ${state?.version ?? ''}`),
    h('span', { class: 'flex-1' }),
    h('span', { class: 'label-sm' }, `${state?.flows ?? 0} FLUX · RUST · HUDSUCKER · TAURI`),
  )
}
