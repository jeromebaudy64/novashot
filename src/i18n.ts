// Catalogue de l'interface : un seul par côté. Ici, tout texte que les webviews montrent, en
// français ET en anglais, sous les mêmes clés. `en` est typé `Strings` (la forme de `fr`) :
// une clé en trop ou en moins dans une langue est une erreur de compilation, et
// `scripts/check-i18n.mjs` rejoue la parité à l'exécution.
//
// Ce module n'importe rien : les gardes le transpilent seul. Les textes du côté Rust (menu de
// notification, titres natifs, pile, occupation) vivent dans `novashot_core::i18n`.

/** Interface language. Closed: French or English. */
export type Lang = "fr" | "en";

/** Every language, in the order of the settings segment. */
export const LANGS: readonly Lang[] = ["fr", "en"];

/** Names of the languages on the settings segment, each in its own language: never translated. */
export const LANG_NAMES: Readonly<Record<Lang, string>> = { fr: "Français", en: "English" };

/** Name of the event Rust sends each open webview when the language changes (payload: code). */
export const LANGUAGE_EVENT = "language-changed";

/** The language of an exact code; `null` for anything else. */
export function asLang(value: unknown): Lang | null {
  return value === "fr" || value === "en" ? value : null;
}

/** Same rule as Rust's `Lang::from_locale`: French for a French primary subtag, else English. */
export function langFromLocale(locale: string | null | undefined): Lang {
  const primary = (locale ?? "").trim().split(/[-_]/)[0] ?? "";
  return primary.toLowerCase() === "fr" ? "fr" : "en";
}

const fr = {
  common: {
    copy: "Copier",
    copied: "Copié",
    save: "Enregistrer",
    annotate: "Annoter",
    done: "Terminé",
    cancel: "Annuler",
    close: "Fermer",
    move: "Déplacer",
  },
  failures: {
    writeFailed: "Écriture impossible",
    clipboardRefused: "Copie impossible",
    generic: "Action impossible",
    purgeRefused: "La purge n'a pas pu se faire.",
    purgeFailed: (count: number): string =>
      count === 1
        ? "1 fichier n'a pas pu être supprimé."
        : `${count} fichiers n'ont pas pu être supprimés.`,
  },
  modes: {
    zone: "Zone",
    window: "Fenêtre",
    fullscreen: "Plein écran",
  },
  hints: {
    space: "Espace",
    escape: "Échap",
    toWindow: "fenêtre",
    backToZone: "revenir à la zone",
    takeScreen: "prendre cet écran",
    fullscreen: "plein écran",
    cancel: "annuler",
  },
  hud: {
    mainScreen: "ÉCRAN PRINCIPAL",
    screen: (rank: number): string => `ÉCRAN ${rank}`,
    window: "FENÊTRE",
  },
  tools: {
    arrow: "Flèche",
    rect: "Rectangle",
    text: "Texte",
    blur: "Flou",
  },
  editor: {
    saveAs: "Enregistrer sous…",
    fit: "Ajuster",
    drag: "Glisser",
    dragHint: "Glisser l'image vers une autre application",
    zoom: (percent: number): string => `${percent} %`,
  },
  stack: {
    title: "Les 10 dernières",
    emptyTitle: "Aucune capture pour l'instant",
    emptyBody: "Les dix dernières apparaîtront ici. Pour commencer, appuyez sur",
    foot: (count: number, cap: number): string =>
      `${count} / ${cap} · les fichiers restent dans le dossier temporaire jusqu'à la purge`,
    clear: "Vider la pile",
  },
  hotkey: {
    ctrl: "Ctrl",
    alt: "Alt",
    shift: "Maj",
    win: "Win",
    stays: (kept: string): string => ` ${kept} reste actif.`,
    empty: "Combinaison incomplète : ajoutez une touche après le modificateur.",
    containsSpace: "Espace ne peut pas faire partie du raccourci de capture.",
    ctrlAlt: "Ctrl + Alt ne peut pas servir au raccourci : c'est AltGr sur un clavier AZERTY.",
    shiftAlone: "Ajoutez Ctrl, Alt ou Win au raccourci — Maj seule ne suffit pas.",
    keyAlone: "Ajoutez Ctrl, Alt ou Win au raccourci — une touche seule ne suffit pas.",
    taken: (combo: string): string =>
      `La combinaison ${combo} est déjà prise par une autre application.`,
    refused: (combo: string): string => `La combinaison ${combo} est refusée.`,
    saveFailed: (error: string): string => `Les réglages n'ont pas pu être écrits : ${error}`,
  },
  settings: {
    title: "Réglages",
    groupLanguage: "LANGUE",
    language: "Langue",
    languageHint: "Langue de l'interface. S'applique tout de suite, sans redémarrer.",
    groupShortcut: "RACCOURCI",
    trigger: "Déclencher la capture",
    triggerHint: "Le seul raccourci global de NovaShot.",
    modify: "Modifier…",
    registrationFailed: "échec d'enregistrement",
    editorShortcuts: "Raccourcis de l'éditeur",
    editorShortcutsHint:
      "Touches nues et Ctrl, actives uniquement dans une fenêtre d'annotation. Non modifiables.",
    groupDestination: "DESTINATION",
    clipboard: "Presse-papiers",
    clipboardHint: "Automatique, en deux représentations : l'image et le chemin du fichier.",
    clipboardAlways: "Ne se désactive pas",
    clipboardWhy: " — c'est le geste du produit.",
    clipboardForms: "image + chemin",
    saveDir: "Dossier de sauvegarde",
    saveDirHint: "Là où Enregistrer écrit, sans demander.",
    choose: "Choisir…",
    fileName: "Nom de fichier",
    fileNameHint: "Motif appliqué à chaque capture.",
    openEditor: "Ouvrir l'éditeur après la capture",
    openEditorHint:
      "Éteint par défaut : la capture est déjà collable, l'annotation est un second geste.",
    showWidget: "Afficher le widget flottant",
    showWidgetHint: "La confirmation « Copié ✓ » et les quatre actions. S'efface seul.",
    corner: "Coin d'apparition du widget",
    cornerHintBefore: "Où il se pose sur l'écran actif. ",
    cornerHintMiddle: " par défaut, à ",
    cornerHintAfter:
      " du bord et au-dessus de la barre des tâches — Design System §07. Les quatre coins se valent : on désigne celui qu'on veut.",
    topLeft: "Haut-gauche",
    topRight: "Haut-droit",
    bottomLeft: "Bas-gauche",
    bottomRight: "Bas-droit",
    groupFormat: "FORMAT ET QUALITÉ",
    format: "Format",
    formatHint: "PNG par défaut : sans perte, avec canal alpha.",
    quality: "Qualité",
    qualityHint: "Sans effet en PNG — le segment reste visible, désactivé.",
    qualityStandard: "Standard",
    qualityHigh: "Élevée",
    qualityMax: "Maximale",
    scale: "Échelle",
    scaleHint: "La capture prend l'échelle de son écran.",
    scaleOrigin: "Écran d'origine",
    groupTemp: "DOSSIER TEMPORAIRE",
    tempFiles: "Chaque capture écrit un fichier",
    tempFilesBefore:
      "C'est la contrepartie du presse-papiers à deux représentations : pour qu'un terminal reçoive un ",
    tempFilesPath: "chemin",
    tempFilesAfter: ", il faut qu'un fichier existe. Il s'accumule ici.",
    reveal: "Révéler",
    autoPurge: "Purger automatiquement",
    autoPurgeHint:
      "Supprime les fichiers plus vieux que le délai choisi. Les captures déjà enregistrées ailleurs ne sont jamais touchées.",
    hours24: "24 h",
    days7: "7 jours",
    days30: "30 jours",
    occupation: "Occupation actuelle",
    occupationHint: "Mise à jour à l'ouverture de la fenêtre.",
    purgeNow: "Purger maintenant",
    updates: "Mises à jour",
    autoUpdate: "Vérifier automatiquement les mises à jour",
    autoUpdateHint: "Au démarrage et toutes les 30 min. Coupe le réseau updater sans relancer.",
    installedVersion: "Version installée",
    installedVersionIs: (version: string): string => `Version installée : v${version}.`,
    available: (version: string): string => `Version ${version} disponible`,
    newerReady: "Une version plus récente est prête.",
    upToDate: "NovaShot est à jour.",
    checkPending: "État vérifié au prochain check.",
    checkOff: "Vérification automatique désactivée.",
    checkFailed: "Vérification impossible — réessayez plus tard",
    downloading: "Téléchargement…",
    install: "Installer et relancer",
    purgeTitle: "Purger le dossier temporaire ?",
    files: (count: number): string => (count === 1 ? "1 fichier" : `${count} fichiers`),
    and: "et",
    purgeBody:
      "seront supprimés définitivement. Les captures que vous avez enregistrées ailleurs ne sont pas concernées, et le presse-papiers n'est pas vidé.",
    purgeDangling: "Un chemin encore collé au presse-papiers cessera de pointer sur un fichier existant.",
    purge: "Purger",
    bytes: (value: number): string => `${value} o`,
    kilobytes: (value: number): string => `${value} Ko`,
    megabytes: (value: number): string => `${value} Mo`,
    gigabytes: (value: number): string => `${value} Go`,
    reset: "Réinitialiser",
  },
  bench: {
    title: "Banc",
    active: "actif",
    failed: "échec d'enregistrement",
    dropYes: "drop entrant : oui",
    dropNo: "drop entrant : non",
    fallback: "Repli",
  },
};

/** Shape of a catalogue: every language carries exactly these keys. */
export type Strings = typeof fr;

const en: Strings = {
  common: {
    copy: "Copy",
    copied: "Copied",
    save: "Save",
    annotate: "Annotate",
    done: "Done",
    cancel: "Cancel",
    close: "Close",
    move: "Move",
  },
  failures: {
    writeFailed: "Couldn't write the file",
    clipboardRefused: "Couldn't copy",
    generic: "Action failed",
    purgeRefused: "The purge couldn't run.",
    purgeFailed: (count: number): string =>
      count === 1 ? "1 file couldn't be deleted." : `${count} files couldn't be deleted.`,
  },
  modes: {
    zone: "Area",
    window: "Window",
    fullscreen: "Full screen",
  },
  hints: {
    space: "Space",
    escape: "Esc",
    toWindow: "window",
    backToZone: "back to area",
    takeScreen: "take this screen",
    fullscreen: "full screen",
    cancel: "cancel",
  },
  hud: {
    mainScreen: "MAIN SCREEN",
    screen: (rank: number): string => `SCREEN ${rank}`,
    window: "WINDOW",
  },
  tools: {
    arrow: "Arrow",
    rect: "Rectangle",
    text: "Text",
    blur: "Blur",
  },
  editor: {
    saveAs: "Save as…",
    fit: "Fit",
    drag: "Drag",
    dragHint: "Drag the image into another app",
    zoom: (percent: number): string => `${percent}%`,
  },
  stack: {
    title: "Last 10",
    emptyTitle: "No screenshots yet",
    emptyBody: "Your last ten will show up here. To start, press",
    foot: (count: number, cap: number): string =>
      `${count} / ${cap} · files stay in the temporary folder until the purge`,
    clear: "Clear the stack",
  },
  hotkey: {
    ctrl: "Ctrl",
    alt: "Alt",
    shift: "Shift",
    win: "Win",
    stays: (kept: string): string => ` ${kept} stays active.`,
    empty: "Incomplete combination: add a key after the modifier.",
    containsSpace: "Space can't be part of the capture shortcut.",
    ctrlAlt: "Ctrl + Alt can't be used for the shortcut: it is AltGr on many keyboards.",
    shiftAlone: "Add Ctrl, Alt or Win to the shortcut — Shift alone isn't enough.",
    keyAlone: "Add Ctrl, Alt or Win to the shortcut — a single key isn't enough.",
    taken: (combo: string): string => `${combo} is already used by another app.`,
    refused: (combo: string): string => `${combo} was refused.`,
    saveFailed: (error: string): string => `Couldn't write the settings: ${error}`,
  },
  settings: {
    title: "Settings",
    groupLanguage: "LANGUAGE",
    language: "Language",
    languageHint: "Interface language. Applies right away, no restart.",
    groupShortcut: "SHORTCUT",
    trigger: "Take a screenshot",
    triggerHint: "NovaShot's only global shortcut.",
    modify: "Change…",
    registrationFailed: "registration failed",
    editorShortcuts: "Editor shortcuts",
    editorShortcutsHint: "Bare keys and Ctrl, active only in an annotation window. Not editable.",
    groupDestination: "DESTINATION",
    clipboard: "Clipboard",
    clipboardHint: "Automatic, in two forms: the image and the file path.",
    clipboardAlways: "Always on",
    clipboardWhy: " — it is what NovaShot does.",
    clipboardForms: "image + path",
    saveDir: "Save folder",
    saveDirHint: "Where Save writes, without asking.",
    choose: "Choose…",
    fileName: "File name",
    fileNameHint: "Pattern applied to every screenshot.",
    openEditor: "Open the editor after capture",
    openEditorHint: "Off by default: the screenshot is ready to paste, annotating is a second step.",
    showWidget: "Show the floating widget",
    showWidgetHint: "The “Copied ✓” confirmation and the four actions. Fades on its own.",
    corner: "Widget corner",
    cornerHintBefore: "Where it lands on the active screen. ",
    cornerHintMiddle: " by default, ",
    cornerHintAfter:
      " from the edge and above the taskbar — Design System §07. All four corners work: pick the one you want.",
    topLeft: "Top left",
    topRight: "Top right",
    bottomLeft: "Bottom left",
    bottomRight: "Bottom right",
    groupFormat: "FORMAT AND QUALITY",
    format: "Format",
    formatHint: "PNG by default: lossless, with an alpha channel.",
    quality: "Quality",
    qualityHint: "No effect on PNG — the segment stays visible, disabled.",
    qualityStandard: "Standard",
    qualityHigh: "High",
    qualityMax: "Maximum",
    scale: "Scale",
    scaleHint: "The screenshot keeps the scale of its screen.",
    scaleOrigin: "Source screen",
    groupTemp: "TEMPORARY FOLDER",
    tempFiles: "Every screenshot writes a file",
    tempFilesBefore: "It is what the two-form clipboard costs: for a terminal to receive a ",
    tempFilesPath: "path",
    tempFilesAfter: ", a file must exist. Files pile up here.",
    reveal: "Reveal",
    autoPurge: "Purge automatically",
    autoPurgeHint:
      "Deletes files older than the chosen delay. Screenshots already saved elsewhere are never touched.",
    hours24: "24 h",
    days7: "7 days",
    days30: "30 days",
    occupation: "Current usage",
    occupationHint: "Updated when the window opens.",
    purgeNow: "Purge now",
    updates: "Updates",
    autoUpdate: "Check for updates automatically",
    autoUpdateHint: "At startup and every 30 min. Turning it off stops update traffic, no restart.",
    installedVersion: "Installed version",
    installedVersionIs: (version: string): string => `Installed version: v${version}.`,
    available: (version: string): string => `Version ${version} available`,
    newerReady: "A newer version is ready.",
    upToDate: "NovaShot is up to date.",
    checkPending: "Checked at the next update check.",
    checkOff: "Automatic checking is off.",
    checkFailed: "Couldn't check — try again later",
    downloading: "Downloading…",
    install: "Install and restart",
    purgeTitle: "Purge the temporary folder?",
    files: (count: number): string => (count === 1 ? "1 file" : `${count} files`),
    and: "and",
    purgeBody:
      "will be permanently deleted. Screenshots you saved elsewhere are not affected, and the clipboard is not cleared.",
    purgeDangling: "A path still on the clipboard will no longer point to an existing file.",
    purge: "Purge",
    bytes: (value: number): string => `${value} B`,
    kilobytes: (value: number): string => `${value} KB`,
    megabytes: (value: number): string => `${value} MB`,
    gigabytes: (value: number): string => `${value} GB`,
    reset: "Reset",
  },
  bench: {
    title: "Bench",
    active: "active",
    failed: "registration failed",
    dropYes: "incoming drop: yes",
    dropNo: "incoming drop: no",
    fallback: "Fallback",
  },
};

/** The catalogue of each language. */
export const CATALOG: Readonly<Record<Lang, Strings>> = { fr, en };
