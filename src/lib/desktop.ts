/**
 * Pont vers l'application de bureau. L'interface est servie par Tauri (ou Vite en dev) ;
 * la disponibilité de `window.__TAURI__` (withGlobalTauri) distingue les deux modes.
 */

export interface ProxyState {
  version: string
  running: boolean
  listen: string
  apiUrl: string
  caCertPath: string
  caMessage: string
  caError: string | null
  desktop: boolean
  caTrusted: boolean
  webviewUrl: string
  diagnostics: string[]
  flows: number
}

interface TauriGlobal {
  core: { invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> }
}

function tauri(): TauriGlobal | null {
  const candidate = (window as unknown as { __TAURI__?: TauriGlobal }).__TAURI__
  return candidate?.core ? candidate : null
}

export function isDesktop(): boolean {
  return tauri() != null
}

export async function getProxyState(): Promise<ProxyState | null> {
  const api = tauri()
  if (!api) return null
  try {
    return await api.core.invoke<ProxyState>('get_state')
  } catch {
    return null
  }
}

export async function startProxy(): Promise<ProxyState> {
  const api = tauri()
  if (!api) throw new Error('fonction disponible uniquement dans l’application de bureau')
  return api.core.invoke<ProxyState>('start_proxy')
}

export async function stopProxy(): Promise<ProxyState> {
  const api = tauri()
  if (!api) throw new Error('fonction disponible uniquement dans l’application de bureau')
  return api.core.invoke<ProxyState>('stop_proxy')
}

/**
 * Appel de l'API locale via l'IPC Tauri. `fetch` direct depuis `tauri://localhost` est
 * bloqué par la WebView : l'IPC reste disponible et sert de transport.
 */
export async function lanCall<T>(path: string, method: 'GET' | 'DELETE' | 'POST' = 'GET', body?: unknown): Promise<T> {
  const api = tauri()
  if (!api) throw new Error('API indisponible hors application de bureau')
  const result = await api.core.invoke<T | { error: string; status: number }>('api_lan', {
    request: { path, method, body: body ?? null },
  })
  // L'IPC ne transporte pas les codes HTTP : une erreur de la route arrive avec son statut.
  if (result && typeof result === 'object' && 'error' in (result as Record<string, unknown>)) {
    const failure = result as { error: string; status: number }
    throw new Error(`${failure.error} (HTTP ${failure.status})`)
  }
  return result as T
}

/** Glissement de la fenêtre depuis la barre de titre (macOS : la page ne peut pas le faire). */
export async function startDrag(): Promise<void> {
  const api = tauri()
  if (!api) return
  await api.core.invoke('start_drag').catch(() => {})
}

export async function installCa(): Promise<string> {
  const api = tauri()
  if (!api) throw new Error('fonction disponible uniquement dans l’application de bureau')
  return api.core.invoke<string>('install_ca')
}

export async function openCaFolder(): Promise<void> {
  const api = tauri()
  if (!api) throw new Error('fonction disponible uniquement dans l’application de bureau')
  await api.core.invoke('open_ca_folder')
}
