# scorPROXY

Proxy d'interception HTTP(S) de bureau, en Rust : capture du trafic (HTTP et HTTPS via MITM),
inspection requête/réponse et **replay** vers l'origine. Interface Tauri reprenant le style
« atelier technique » des outils de développement modernes (noir, traits 1 px, accent blanc).

## Pourquoi

Caido et Burp Suite font très bien le travail, mais leurs fonctions avancées d'interception et de
fuzzing vivent derrière une licence payante. scorPROXY explore une alternative libre et
scriptable, écrite en Rust : un proxy d'interception et de replay utilisable au quotidien, sans
limite de licence sur l'usage. La feuille de route est plus bas.

## Ce qui fonctionne aujourd'hui

- **Proxy d'interception** (`scorproxy-core/src/proxy.rs`, basé sur `hudsucker`) :
  - HTTP en clair (requêtes en forme absolue) et HTTPS (CONNECT + certificat signé à la volée) ;
  - corps lus en entier, décodés (gzip, deflate, br, zstd) pour l'inspection, puis ré-encodés
    si le client a annoncé accepter le codage d'origine ;
  - journal en mémoire borné, poussé en direct à l'interface (WebSocket `/ws`).
- **Inspecteur** : requêtes/réponses regroupées par hôte, entêtes ordonnés, corps (JSON coloré,
  texte, aperçu hexadécimal pour le binaire), export `curl`.
- **Replay** : édition (méthode, URL, entêtes, corps — binaire en base64) puis envoi direct à
  l'origine ; option « TLS libre » pour les cibles de test à certificat auto-signé.
- **CA** : réutilise vos PEM existants (`*-ca.pem` + `*-ca.key`, clé PKCS#8), ou en génère une
  au premier démarrage dans `~/Library/Application Support/scorPROXY/ca`.
- **Packaging** : application macOS `.app` avec l'interface embarquée dans le binaire
  (`src-tauri/build.rs`), proxy démarré depuis l'interface.

## Configuration de la CA

Le proxy signe les certificats HTTPS qu'il présente au client. Pour que le navigateur les
accepte, la **CA qui signe les feuilles** doit être dans le trousseau système (elle est indiquée
dans Réglages → Certificat) : « Toujours approuver » pour SSL.

Vos fichiers :

```
~/Library/Application Support/scorPROXY/ca/
├── <nom>-ca.pem   # certificat de la CA qui signe (à installer)
└── <nom>-ca.key   # clé privée PKCS#8
```

Si vous fournissez une chaîne racine → intermédiaire, c'est l'intermédiaire (`-ca.pem`) qui est
utilisé : `hudsucker` ne transmet que la feuille au client, il faut donc installer la CA
émettrice elle-même, faute de quoi la chaîne ne se valide pas.

Options d'environnement : `SCORPROXY_LISTEN` (défaut `127.0.0.1:8080`), `SCORPROXY_CA_DIR`,
`SCORPROXY_CA_ORG` (génère une CA si le répertoire est vide), `SCORPROXY_MAX_FLOWS`.

## Démarrage

```sh
# dépendances de l'interface
npm install

# application de bureau (dev)
npm run tauri

# application macOS packagée
npm run tauri:build   # → src-tauri/target/release/bundle/macos/scorPROXY.app

# proxy + API sans fenêtre (tests, navigateur)
npm run headless      # proxy 127.0.0.1:8080, API 127.0.0.1:1421
npm run dev           # interface sur http://127.0.0.1:1420, /api et /ws relayés
```

## Architecture

```
scorproxy-core/          cœur Rust sans interface
  src/proxy.rs           proxy MITM (hudsucker) : capture, interception TLS, journal
  src/capture.rs         journal de trafic, flux « en cours » par connexion, événements
  src/replay.rs          replay et attaques (parallélisme borné)
  src/codec.rs           décodage/ré-encodage gzip, deflate, br, zstd
  src/certs.rs           CA (PEM existants ou génération), feuilles par hôte
  src/api.rs             API locale (axum) : flux, replay, WebSocket, interface embarquée
src-tauri/               application de bureau (Tauri 2)
  src/lib.rs             commandes (état, démarrage/arrêt, replay), fenêtre sans bordure
  build.rs               construit puis embarque `dist/` dans le binaire
src/                     interface (TypeScript, sans framework)
  app.ts                 shell, navigation, raccourcis
  ui/                    journal, inspecteur, replay, réglages
```

API locale (boucle locale uniquement, origines et `Host` vérifiés) :

| Méthode | Route | Rôle |
|---|---|---|
| GET | `/api/flows` | instantané du journal |
| GET / DELETE | `/api/flows/{id}` | détail / suppression d'un flux |
| DELETE | `/api/flows` | vidage du journal |
| GET | `/api/replay/from/{id}` | brouillon de replay depuis un flux |
| POST | `/api/replay` | envoi direct à l'origine |
| WS | `/ws` | flux d'événements (`flow-started`, `flow-completed`, …) |

## Limites connues

- **MITM vers la machine même** : si l'origine visée par un tunnel CONNECT est l'hôte du proxy
  lui-même (tests locaux), `hudsucker` réécrit l'URI du tunnel et la connexion amont vise le
  port de l'URL plutôt que celui du tunnel → échec en 502. Les cibles distantes ne sont pas
  touchées.
- **HTTP/2** : capture non décodée (le trafic HTTP/2 n'est pas journalisé ; HTTP/1.1 l'est).
- **Corps** : plafonnés à 32 Mo pour l'inspection.
- **Interception interactive, hits, intruder, WebSocket** : hors périmètre de cette version.

## Feuille de route

- **Journal plat** à la façon de Caido, avec colonnes ID, hôte, méthode, chemin et query,
  statut, taille, temps de réponse et heure de départ, trié par ID décroissant.
- **Inspecteur en bas de l'écran**, requête et réponse côte à côte, avec la barre de résumé
  et les boutons Curl et Replay.
- **Terminal intégré** pour exécuter des scripts Python liés aux requêtes capturées.
- **Wordlists** : glisser un dossier et le retrouver dans les fonctions de bruteforce et de
  fuzzing.
- **Palette** alignée sur le thème VS Code Dark+ (appliquée, vérification visuelle à faire).

## Vérifications

```sh
npm run check   # tests Rust, typage et build de l'interface, compilation de l'app
```
