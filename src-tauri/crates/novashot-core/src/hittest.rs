//! Which windows of the user's desktop may be captured. Pure, and **without a title**.
//!
//! Le mode fenêtre énumère les fenêtres de l'utilisateur, et le titre d'une fenêtre est une
//! donnée personnelle. La protection vit ici, dans les **types** : ni le candidat rendu par la
//! plateforme, ni le rectangle servi au front ne portent de champ texte. Aucune webview ne peut
//! donc obtenir un titre par ce chemin, quelle que soit celle qui appelle (amendement ACL du
//! 2026-08-23 : la liste `windows` d'une capability ne filtre pas les commandes applicatives).
//!
//! **Ce module ne résout pas de point.** La correction du plan du 2026-08-24 fait porter au
//! commit un **index** dans la liste gelée : le hit-test de survol vit là où le pointeur vit,
//! dans `src/windowmode.ts`, et il n'a pas de jumeau ici. Un `topmost_at` côté Rust n'aurait
//! plus d'appelant produit — et deux implémentations du même fait sont exactement ce que la
//! jurisprudence de preuve (règle 3) demande d'éviter.

use crate::geom::WindowId;
use crate::multi::VirtualRect;

/// Who a top-level window belongs to. Only [`WindowOwner::Foreign`] windows are capturable —
/// the rule is a **whitelist**, so a variant added tomorrow is excluded without anyone having
/// to list it as forbidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowOwner {
    /// A window of another application: the only kind the user can capture.
    Foreign,
    /// One of the N NovaShot overlays covering the screens.
    NovaShotOverlay,
    /// The NovaShot widget.
    NovaShotWidget,
    /// The NovaShot `main` window.
    NovaShotMain,
    /// Any other NovaShot surface. Safe fallback: a window of ours we failed to name is still
    /// ours, and is still never captured.
    NovaShotOther,
    /// A shell window that is not an application (`WS_EX_TOOLWINDOW` on Windows: the desktop
    /// background, the taskbars, helper surfaces). **Septième catégorie d'exclusion**, ajoutée
    /// à la spec par l'amendement du 2026-08-24 : mesuré sur ce poste, `Progman` couvre le
    /// bureau virtuel entier (8960 × 1661), et sans cette exclusion la clause voisine
    /// « bureau nu → 0 highlight » de la même section devenait intenable.
    NotAnApp,
}

impl WindowOwner {
    /// The next variant in declaration order. The `match` is exhaustive, so a variant cannot be
    /// added without an arm here — chain it, and [`WindowOwner::all`] picks it up on its own.
    const fn next(self) -> Option<Self> {
        match self {
            Self::Foreign => Some(Self::NovaShotOverlay),
            Self::NovaShotOverlay => Some(Self::NovaShotWidget),
            Self::NovaShotWidget => Some(Self::NovaShotMain),
            Self::NovaShotMain => Some(Self::NovaShotOther),
            Self::NovaShotOther => Some(Self::NotAnApp),
            Self::NotAnApp => None,
        }
    }

    /// Every owner, walked through [`Self::next`]. Sweeps written against this list stay
    /// complete when a variant is added — provided the new arm chains it in, which the doc on
    /// `next` asks for and which a variant left off-chain would silently skip.
    pub fn all() -> Vec<Self> {
        let mut owners = vec![Self::Foreign];
        while let Some(next) = owners.last().expect("seeded").next() {
            owners.push(next);
        }
        owners
    }
}

/// One top-level window as the platform reported it, before the hit-test exclusions.
/// Carries geometry, identity and state — **nothing that could hold text**.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowCandidate {
    pub id: WindowId,
    pub bbox: VirtualRect,
    pub z: u32,
    pub owner: WindowOwner,
    pub minimized: bool,
    pub visible: bool,
}

/// A window the user may capture: its identity, its extended frame bbox (platform shadow and
/// DWM margin included) and its z rank, 0 being the frontmost. **No title.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowRect {
    pub id: WindowId,
    pub bbox: VirtualRect,
    pub z: u32,
}

/// The windows the user may capture, **front to back**.
///
/// The **seven** exclusions of spec § 2.3 (amendment of 2026-08-24), and the rule behind each:
///   — ①②③⑦ the owner must be [`WindowOwner::Foreign`]. That is a whitelist: the NovaShot
///     overlays, the widget, `main`, any other surface of ours, and the shell windows that are
///     not applications all fall out of it at once;
///   — ④⑤ minimized and invisible windows (cloaked ones included, on Windows) are out;
///   — ⑥ an empty bbox is out.
///
/// The returned order carries **all** of the z policy, and it carries it for two consumers:
/// the front takes « the first rect carrying the point », and the index of a commit addresses
/// this very list. A change of order would therefore crop a window other than the lit one.
pub fn hit_testable(candidates: &[WindowCandidate]) -> Vec<WindowRect> {
    let mut kept: Vec<WindowRect> = candidates
        .iter()
        .filter(|hit| hit.owner == WindowOwner::Foreign)
        .filter(|hit| !hit.minimized && hit.visible)
        .filter(|hit| hit.bbox.width > 0 && hit.bbox.height > 0)
        .map(|hit| WindowRect {
            id: hit.id,
            bbox: hit.bbox,
            z: hit.z,
        })
        .collect();
    // Tri STABLE : à z égal, l'ordre d'énumération de la plateforme est conservé, et c'est la
    // première listée qui gagne le point — la règle est écrite, pas laissée au hasard.
    kept.sort_by_key(|hit| hit.z);
    kept
}
