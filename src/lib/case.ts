/**
 * Casse des noms d'entêtes, comme dans les proxies d'interception (Caido, Burp) : un nom
 * connu prend sa forme canonique (`Host`, `Content-Type`, `User-Agent`), un nom inconnu voit
 * sa première lettre en capitale. L'affichage du message uniquement, l'envoi garde l'original.
 */

/** Formes canoniques employées par les implémentations HTTP courantes. */
const CANONICAL: Record<string, string> = {
  accept: 'Accept',
  'accept-charset': 'Accept-Charset',
  'accept-encoding': 'Accept-Encoding',
  'accept-language': 'Accept-Language',
  'accept-ranges': 'Accept-Ranges',
  age: 'Age',
  allow: 'Allow',
  authorization: 'Authorization',
  'cache-control': 'Cache-Control',
  'content-disposition': 'Content-Disposition',
  'content-encoding': 'Content-Encoding',
  'content-language': 'Content-Language',
  'content-length': 'Content-Length',
  'content-location': 'Content-Location',
  'content-range': 'Content-Range',
  'content-security-policy': 'Content-Security-Policy',
  'content-type': 'Content-Type',
  cookie: 'Cookie',
  date: 'Date',
  dnt: 'DNT',
  etag: 'ETag',
  expect: 'Expect',
  expires: 'Expires',
  forwarder: 'Forwarded',
  forwarded: 'Forwarded',
  from: 'From',
  host: 'Host',
  'if-match': 'If-Match',
  'if-modified-since': 'If-Modified-Since',
  'if-none-match': 'If-None-Match',
  'if-range': 'If-Range',
  'if-unmodified-since': 'If-Unmodified-Since',
  'last-modified': 'Last-Modified',
  link: 'Link',
  location: 'Location',
  origin: 'Origin',
  pragma: 'Pragma',
  'proxy-authorization': 'Proxy-Authorization',
  'proxy-connection': 'Proxy-Connection',
  range: 'Range',
  referer: 'Referer',
  'referer-policy': 'Referrer-Policy',
  'referrer-policy': 'Referrer-Policy',
  refresh: 'Refresh',
  'retry-after': 'Retry-After',
  'sec-ch-ua': 'Sec-CH-UA',
  'sec-ch-ua-mobile': 'Sec-CH-UA-Mobile',
  'sec-ch-ua-platform': 'Sec-CH-UA-Platform',
  'sec-fetch-dest': 'Sec-Fetch-Dest',
  'sec-fetch-mode': 'Sec-Fetch-Mode',
  'sec-fetch-site': 'Sec-Fetch-Site',
  'sec-fetch-user': 'Sec-Fetch-User',
  'sec-websocket-accept': 'Sec-WebSocket-Accept',
  'sec-websocket-key': 'Sec-WebSocket-Key',
  server: 'Server',
  'set-cookie': 'Set-Cookie',
  'strict-transport-security': 'Strict-Transport-Security',
  te: 'TE',
  trailer: 'Trailer',
  'transfer-encoding': 'Transfer-Encoding',
  'upgrade-insecure-requests': 'Upgrade-Insecure-Requests',
  'user-agent': 'User-Agent',
  vary: 'Vary',
  via: 'Via',
  'www-authenticate': 'WWW-Authenticate',
  'x-content-type-options': 'X-Content-Type-Options',
  'x-frame-options': 'X-Frame-Options',
  'x-requested-with': 'X-Requested-With',
  'x-xss-protection': 'X-XSS-Protection',
  // Ligne de départ (méthode et version HTTP).
  get: 'GET',
  post: 'POST',
  put: 'PUT',
  patch: 'PATCH',
  delete: 'DELETE',
  head: 'HEAD',
  options: 'OPTIONS',
  trace: 'TRACE',
  connect: 'CONNECT',
  'http/1.1': 'HTTP/1.1',
  'http/1.0': 'HTTP/1.0',
  'http/2': 'HTTP/2',
  'http/3': 'HTTP/3',
}

/**
 * Forme canonique connue ; sinon, première lettre de chaque segment en capitale
 * (`x-pwnfox-color` → `X-Pwnfox-Color`), sans toucher au reste du nom.
 */
export function headerCase(name: string): string {
  const trimmed = name.trim()
  const known = CANONICAL[trimmed.toLowerCase()]
  if (known) return known
  return trimmed
    .split('-')
    .map((part) => (part ? part[0].toUpperCase() + part.slice(1) : part))
    .join('-')
}
