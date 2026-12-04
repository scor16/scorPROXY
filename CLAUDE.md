# Notes de travail — scorPROXY

Instructions durables pour les sessions sur ce dépôt. Complètent le profil opérateur global
(typographie française, pas de code ni de commit sans accord explicite).

## Capture d'écran d'une application macOS, même recouverte

`tools/shoot.swift` capture une fenêtre par identifiant ou par nom avec ScreenCaptureKit :
la fenêtre peut être derrière une autre fenêtre. Le bundle n'est pas versionné (compilé
après modification du source) :

```sh
# Compiler l'outil (une fois, ou après modification de tools/shoot.swift).
mkdir -p tools/shoot/shoot.app/Contents/MacOS
cp tools/shoot-info.plist tools/shoot/shoot.app/Contents/Info.plist
swiftc -O tools/shoot.swift -o tools/shoot/shoot.app/Contents/MacOS/shoot
codesign --force --sign - --identifier fr.scorproxy.shoot tools/shoot/shoot.app

# Lister les fenêtres (id, application, dimensions, position, titre).
swift tools/windows.swift scor

# Capturer : motif de nom, ou identifiant exact.
tools/shoot/shoot.app/Contents/MacOS/shoot scor /tmp/app.png
tools/shoot/shoot.app/Contents/MacOS/shoot --id 14380 /tmp/app.png
```

- La première capture peut déclencher une demande d'autorisation
  **Enregistrement d'écran** pour `shoot`. L'accorder dans Réglages Système →
  Confidentialité et sécurité, puis relancer l'outil.
- La fenêtre principale est la plus grande de l'application ; les barres de titre
  (`1512 × 33`) ne sont pas la fenêtre.
- Une fenêtre minimisée n'a pas de contenu à capturer : la restaurer d'abord.

**Ce qui ne fonctionne pas et pourquoi**

- **`screencapture -l <id>`** sans permission d'enregistrement d'écran pour le terminal :
  image noire. Avec la permission, la fenêtre non au premier plan peut rester noire (WebKit).
- **ScreenCaptureKit depuis un script nu** (`swift fichier.swift`) : plante
  (`CGS_REQUIRE_INIT`) ou renvoie `-3811` : il exige un bundle signé.
- **Clic synthétique** (System Events) : bloqué pour l'assistant (`-25208`).

## Workflow Git

- Travail sur la branche `dev`, poussée sur `origin` (`https://github.com/scor16/scorPROXY.git`).
- **La fusion sur `main` est décidée par Tom** : ne jamais fusionner ni pousser `main` sans son
  accord explicite pour ce merge précis.
- **Un commit par fonctionnalité, amélioration ou correctif qui fonctionne**, dès qu'il
  tourne. Pas de commit fourre-tout en fin de session, pas de travail perdu faute d'être
  enregistré.
- Tom autorise le commit et le push à chaque fonctionnalité validée : vérifier le message,
  commiter sur `dev`, pousser, puis continuer.
- Message à l'impératif, une ligne de résumé (« ui : modes Pretty, Too pretty et Raw »),
  puis le pourquoi du changement en corps, et l'attribution en pied :
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Boucle de développement

```sh
npm run proxy:dev   # terminal 1 : proxy :8080, API :1421, écho :8888, historique sur disque
npm run tauri       # terminal 2 : interface par Vite (:1420), rechargement à chaud
```

- Une sauvegarde TS/CSS recharge l'interface sans reconstruire l'app. Les changements Rust
  recompilent et relancent l'application.
- `SCORPROXY_EVENTS_FILE` (posé par `proxy:dev`) recopie les événements : l'interface
  rechargée relit l'historique au lieu d'afficher une liste vide.
- Placement de la fenêtre : `SCORPROXY_POSITION=-2165,-1080` place l'application sur le
  troisième écran (coordonnées globales, voir `swift tools/windows.swift`).
- La version packagée reste la seule à valider les permissions, l'IPC de l'application et
  l'empaquetage : rejouer `npx tauri build` avant une livraison.

## Pilotage et test

- L'interface de l'application passe par l'origine Tauri (`tauri://localhost`) : c'est la
  seule origine autorisée pour les commandes IPC. La servir en HTTP fait refuser `api_lan`
  par l'ACL Tauri. Ne pas revenir à une interface servie en HTTP sans capacité `remote`.
- **Serveur d'écho HTTP** (cible de test pour le replay) : démarré avec l'application sur
  `http://127.0.0.1:8888` (`SCORPROXY_ECHO=127.0.0.1:<port>` pour l'imposer), ou seul avec
  `npm run echo`. Toute méthode, toute route renvoie un JSON décrivant la requête reçue
  (`method`, `path`, `query`, `headers`, `body`, corps `json` décodé). `GET /status/404`
  répond 404.
- **Capture** : `tools/shoot` (voir plus haut), lire l'image avec l'outil de lecture de
  fichiers pour vérifier l'interface.
- Le journal ne doit pas afficher « Aucun trafic » quand le compteur indique des flux : toute
  régression vient de `mount()` dans `src/ui/dom.ts` (une vue remontée dans le même
  constructeur écrasait le journal).

## Vérifications

- `npm run check` : tests Rust, typage et build de l'interface, compilation de l'app.
- Test du journal et du replay : lancer l'app, générer du trafic
  (`curl -x http://127.0.0.1:8080 https://httpbin.org/json`, POST vers l'écho :
  `curl -x http://127.0.0.1:8080 -X POST -H 'content-type: application/json' -d '{"a":1}' http://127.0.0.1:8888/api`),
  puis capturer la fenêtre avec `tools/shoot`. Une cible HTTPS locale passe par l'URL
  `https://` avec « TLS libre » sur l'écran Replay.

## Conserver les sources : une passe de nettoyage a déjà effacé des correctifs

Une restructuration d'affichage a un jour ramené `detail.ts`, `traffic.ts`, `main.ts`, `styles.css`
et `message.ts` à un état antérieur (perte des modes, des poignées et des colonnes réglables).
Avant tout commit, vérifier que les fonctionnalités attendues sont toujours dans `dist/` :

```sh
grep -c "Too pretty" dist/assets/index-*.js   # > 0 : modes présents
grep -o "col-grip\|split-handle\|msg-line" dist/assets/index-* | sort | uniq -c
```

Un fichier réécrit intégralement (héredoc complet) est un risque : préférer `Edit` ciblé.

## La mise en page des volets côte à côte

Les conteneurs `.split-x` (inspecteur, repeater) ont trois colonnes : premier volet, poignée,
second volet. Une règle CSS qui déclare un `.compare` ou `.repeater-grid` en deux colonnes
sans la poignée attribue au second volet une largeur nulle (panneau vide à droite).
Vérifier par capture après toute retouche de `.split` dans `src/styles.css`.
