# Packaging Windows — NovaShot (phase 5)

## Build reproductible

Build CPU, pas de CUDA. `CARGO_TARGET_DIR` facultatif, en slashes (MAX_PATH).
Sur un poste où npm pend en IPv6, un préchargement qui force IPv4 se passe par
`NODE_OPTIONS` avec un chemin **absolu** (un chemin relatif casse dans les
sous-process npm) — ce shim est un outil de poste, pas une pièce du dépôt :

```powershell
# $env:NODE_OPTIONS="--require <chemin absolu>\force-ipv4.cjs"   # poste IPv6 cassé seulement
$env:CARGO_TARGET_DIR="<dossier-cible>"   # facultatif
npx tauri build
```

Prérequis poste : Rust stable · Node 20+. Artefact :
`NovaShot_<version>_x64_en-US.msi` sous `<dossier-cible>\release\bundle\msi\` (si
`CARGO_TARGET_DIR` est posé) ou `src-tauri\target\release\bundle\msi\`.
`bundle.targets` = `["msi"]` : aucun installeur NSIS.

**Points réseau, énumérés** (hors updater, lot 5.2/5.3) :
- *(1) Au build* : le premier build MSI peut télécharger l'outillage **WiX** (Tauri).
- *(2) À l'installation, chez l'utilisateur* : si le **WebView2** Runtime est
  absent (rare — préinstallé sur Windows 10/11), l'installeur télécharge son
  bootstrapper (`webviewInstallMode: downloadBootstrapper`, épinglé dans
  `tauri.conf.json`). Une machine hors-ligne SANS WebView2 ne peut pas terminer
  l'installation — documenté, aucun impact sur le flux `Alt+S` → capture →
  presse-papiers (0 réseau).

## Contenu du bundle (invariants v1)

- **Fonts embarquées** (Space Grotesk, IBM Plex Sans, JetBrains Mono via
  `@fontsource`) : dans les assets front compilés DANS l'exe — aucun CDN
  (`fonts.googleapis.com` / `fonts.gstatic.com`).
- **Aucun modèle whisper**, aucun `ggml-*.bin` : NovaShot n'en a pas.
- Taille attendue de l'installeur : **< 30 Mo** (chiffre relevé au rapport de
  livraison du lot).
- Icônes : mark officiel (planche NovaShot, référence sur foncé) via
  `npx tauri icon maquette/exports/novashot.png` → `icon.ico` / PNG / `.icns`.
  Zone de notification : `node scripts/generate-tray-icon.mjs` depuis `novashot.png` (barre
  sombre) et `novashot-clair.png` (barre claire), trames 16–32 px. Gate `scripts/check-icons.mjs`.

## v1 NON signée — SmartScreen (décision, jamais contourné)

Le MSI n'est pas signé Authenticode en v1 : au premier lancement, Windows
**SmartScreen** affiche « Windows a protégé votre ordinateur » (éditeur
inconnu). C'est attendu et assumé :

1. Cliquer « Informations complémentaires » → « Exécuter quand même ».
2. Sur un poste avec **Smart App Control** (SAC) actif, le binaire non signé
   peut être bloqué sans ce bouton : ajouter une exception locale, ou
   désactiver SAC — **jamais** de contournement automatisé.

La réputation SmartScreen se construira après signature. Aucun code du dépôt
ne contourne SmartScreen ni SAC.

## Hook de signature (inactif par défaut)

`tauri.conf.json > bundle.windows.signCommand` appelle
`scripts/sign-windows.ps1` pour chaque artefact (`%1`) :

- **Sans `NOVASHOT_SIGN_THUMBPRINT`** : no-op (exit 0) → build non signé,
  aucun échec, 0 appel `signtool`.
- **Pour signer** (dès qu'un certificat code-signing existe) :

```powershell
$env:NOVASHOT_SIGN_THUMBPRINT = "<empreinte SHA1 du certificat (magasin CurrentUser/My)>"
$env:NOVASHOT_SIGN_TIMESTAMP_URL = "http://timestamp.digicert.com"  # défaut si absent
# $env:NOVASHOT_SIGN_TOOL = "C:\...\signtool.exe"  # si signtool hors PATH (Windows SDK)
npx tauri build
```

Aucun repli sur les variables d'une autre application : produit neuf, seules
les `NOVASHOT_SIGN_*` sont lues.

Tout échec `signtool` (outil absent, certificat introuvable, refus) **fait
échouer le build**. Jamais un artefact non signé qui se fait passer pour
signé.

### Checklist certificat (plus tard)

- [ ] Choisir : OV classique (Certum/Sectigo…) ou **Azure Trusted Signing**
      (un certificat couvre toutes les apps de l'éditeur).
- [ ] Installer le certificat dans le magasin utilisateur, relever l'empreinte.
- [ ] Poser les variables ci-dessus, rebuild, vérifier la signature
      (`signtool verify /pa <msi>` + onglet Signatures numériques).
- [ ] Re-tester SmartScreen sur profil propre.

## Installation / désinstallation

- Install : MSI standard WiX **par-machine** → **élévation UAC requise**. Un
  `msiexec /i … /qn` non élevé échoue en **1603**. Raccourci menu Démarrer,
  entrée « Applications installées ».
- Désinstallation : retire exe et raccourcis. **L'app-data est CONSERVÉ**
  (`%APPDATA%\com.novashot.desktop` : prefs JSON, pile) — les captures
  appartiennent à l'utilisateur ; suppression manuelle du dossier si souhaitée.

Banc install réel (double-clic, UAC, SmartScreen, désinstall, app-data
conservé) : **à vérifier** opérateur — ce document décrit la procédure, il ne
la joue pas à la place de l'utilisateur.

## Mise à jour intégrée & publication (lots 5.2 / 5.3)

L'app embarque `tauri-plugin-updater` : check au `setup` (opt-out réglage
`auto_update_check`) + installation depuis Réglages › Mises à jour. Endpoint :
`latest.json` de la DERNIÈRE release du repo public
`jeromebaudy64/nova-shot-releases` (binaires seulement ; le code source vit dans un dépôt
distinct).
Chaque artefact est signé minisign ; la pubkey est dans `tauri.conf.json`, un
artefact non signé est refusé par le plugin.

**Publier une release** :

La version vit dans **trois manifestes** qui doivent rester alignés :
`package.json`, `src-tauri/Cargo.toml` et `src-tauri/tauri.conf.json`. Les
bumper **ensemble** avant de publier. `scripts/release.ps1` lit les trois et
**échoue** si l'un diverge de `-Version` (garde de cohérence — évite une
release fantôme ou un updater comparant la mauvaise version). Le message
d'échec énumère les trois chemins avec les valeurs lues.

```powershell
# 1. Bumper "version" dans les TROIS manifestes (package.json, src-tauri/Cargo.toml,
#    src-tauri/tauri.conf.json) au même semver — l'updater compare tauri.conf.json.
# 2. Clé updater (générée une fois par `npx tauri signer generate`, HORS repo) :
$env:TAURI_SIGNING_PRIVATE_KEY_PATH = "$env:USERPROFILE\.tauri\novashot-updater.key"
# 3. Build CPU + signature updater + latest.json + gh release :
powershell -File scripts/release.ps1 -Version 0.2.0 -Notes "..."
```

`-Repo` défaut : `jeromebaudy64/nova-shot-releases`. Build : `npx tauri build`
(shim IPv4 + `CARGO_TARGET_DIR` déjà dans l'env appelant) — **pas**
`build-gpu.ps1`.

Sans `TAURI_SIGNING_PRIVATE_KEY` **et** sans `TAURI_SIGNING_PRIVATE_KEY_PATH` :
le script refuse (exit ≠ 0), 0 `tauri build`, 0 `gh release create`. Si seul
le PATH est fourni, le script charge le contenu dans
`TAURI_SIGNING_PRIVATE_KEY` (Tauri v2 **ignore** `_PATH`). Si
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD` est absent, il est posé à `""` (clé sans
mot de passe — évite le prompt / « Wrong password »).

Le MSI attendu est `NovaShot_<Version>_x64_en-US.msi` sous
`src-tauri/target/release/bundle/msi` **et/ou**
`$env:CARGO_TARGET_DIR/release/bundle/msi` (ce poste pose `CARGO_TARGET_DIR`).
Un `.sig` voisin est exigé. `latest.json` n'annonce que
`platforms.windows-x86_64` ; `url` se termine par ce nom de MSI ;
`signature` = contenu **trimé** du `.sig`. Aucune clé privée dans le JSON.

⚠️ La clé privée (`%USERPROFILE%\.tauri\novashot-updater.key`) n'est JAMAIS
committée ni loggée ; sa perte rend le parc installé non-updatable — la
sauvegarder. Le réseau updater vit uniquement au setup (opt-out) et sur
action Réglages — jamais dans le flux `Alt+S` → capture → presse-papiers.

**Build local sans clé updater** :

`createUpdaterArtifacts: true` en conf (lot 5.2) fait échouer un
`npx tauri build` sans clé (« A public key has been found, but no private
key »). Pour un bundle local :

```powershell
npx tauri build --config '{"bundle":{"createUpdaterArtifacts":false}}'
```

La **première release réelle** (vN+1 détectée par une app installée) est
**à vérifier** opérateur — ce lot livre le script et le repo public (README),
il ne publie pas de v `0.1.0`.

## Hors périmètre v1 (ce document)

Signature Authenticode **effective** (le hook est prêt, le certificat non).
Notarisation macOS = phase 6. Stores. NSIS.
