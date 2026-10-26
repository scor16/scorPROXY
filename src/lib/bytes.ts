/**
 * Conversions d'octets et détection de type pour l'affichage. Aucune perte : tout ce qui
 * est envoyé / reçu passe par ces deux fonctions et revient identique.
 */

export function b64encode(bytes: Uint8Array): string {
  let binary = ''
  const chunk = 0x8000
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk))
  }
  return btoa(binary)
}

export function b64decode(text: string): Uint8Array {
  const binary = atob(text)
  const out = new Uint8Array(binary.length)
  for (let i = 0; i < binary.length; i++) out[i] = binary.charCodeAt(i)
  return out
}

const utf8 = new TextDecoder('utf-8', { fatal: false })

/** `true` si les octets se décodent en UTF-8 valide (et sans caractères de contrôle). */
export function isTextual(bytes: Uint8Array): boolean {
  if (!bytes.length) return true
  const control = bytes.subarray(0, 4096).some((b) => b < 0x09 || (b > 0x0d && b < 0x20 && b !== 0x1b))
  if (control) return false
  try {
    new TextDecoder('utf-8', { fatal: true }).decode(bytes.subarray(0, 65536))
    return true
  } catch {
    return false
  }
}

export function toText(bytes: Uint8Array): string {
  return utf8.decode(bytes)
}

export function fromText(text: string): Uint8Array {
  return new TextEncoder().encode(text)
}

export type Kind =
  | 'none'
  | 'text'
  | 'json'
  | 'form'
  | 'xml'
  | 'html'
  | 'javascript'
  | 'image'
  | 'binary'

/** Type d'affichage déduit du Content-Type, puis de la forme du corps. */
export function detectKind(contentType: string, text: string, binary: boolean): Kind {
  const ct = contentType.toLowerCase().split(';')[0].trim()
  if (ct.includes('json')) return 'json'
  if (ct.includes('x-www-form-urlencoded')) return 'form'
  if (ct.includes('html')) return 'html'
  if (ct.includes('xml')) return 'xml'
  if (ct.includes('javascript') || ct.includes('ecmascript')) return 'javascript'
  if (ct.startsWith('image/') || ct.startsWith('audio/') || ct.startsWith('video/') || ct.includes('font')) return 'binary'
  if (binary) return 'binary'
  const head = text.trimStart()[0]
  if (head === '{' || head === '[') return 'json'
  if (head === '<') return text.trimStart().startsWith('<!') || /<\/?html/i.test(text.slice(0, 200)) ? 'html' : 'xml'
  return 'text'
}
