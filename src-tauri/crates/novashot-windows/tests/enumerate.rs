//! Lot 2.3 — énumération z-ordonnée des fenêtres, sans jamais lire un titre.
//! Oracle : `.claude/specs/phase-2-modes-multi-ecrans.md` § 2.3.
//!
//! Deux natures de preuve, distinguées :
//!   — un **banc réel** sur le bureau de la machine qui exécute les tests (il y a donc des
//!     fenêtres, mais pas les mêmes d'une exécution à l'autre : les assertions portent sur des
//!     invariants de forme, jamais sur une fenêtre nommée) ;
//!   — des **gardes de source**, qui disent ce que le module a le droit d'importer et
//!     d'appeler. La liste d'imports est une liste BLANCHE : tout symbole nouveau la fait
//!     tomber, y compris un lecteur de titre auquel personne n'a pensé.

use novashot_core::{hit_testable, WindowOwner};
use novashot_windows::list_windows;

const SOURCE: &str = include_str!("../src/enumerate.rs");

/// Banc réel : le bureau porte des fenêtres, et l'énumération en rend une liste z-ordonnée.
#[test]
fn the_desktop_enumerates_windows_in_a_strict_z_order() {
    let candidates = list_windows(&[]).expect("EnumWindows must answer");
    assert!(
        candidates.len() > 5,
        "a live Windows desktop always carries more than a handful of top-level windows, got {}",
        candidates.len()
    );

    let zs: Vec<u32> = candidates.iter().map(|hit| hit.z).collect();
    let mut sorted = zs.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(
        zs, sorted,
        "z is the enumeration rank: strictly increasing, front to back, no duplicate"
    );
    assert_eq!(zs.first(), Some(&0), "the frontmost window ranks 0");
}

/// Après exclusion, il reste des fenêtres capturables, toutes de surface non nulle, et le
/// **fond du bureau n'en fait pas partie** : aucune ne couvre le bureau virtuel entier.
///
/// Mesuré sur ce poste le 2026-08-24 : `Progman` (le fond du bureau, 8960 × 1661 sur trois
/// écrans) et `Shell_TrayWnd` (la barre des tâches) portent `WS_EX_TOOLWINDOW` — c'est ce
/// drapeau, et lui seul, qui les tient dehors. Sans lui, survoler le bureau nu allumerait
/// l'écran entier, ce que la spec interdit (« bureau nu → 0 highlight »).
#[test]
fn the_hit_testable_set_holds_real_windows_and_not_the_desktop_background() {
    let candidates = list_windows(&[]).expect("EnumWindows must answer");
    let kept = hit_testable(&candidates);
    assert!(
        !kept.is_empty(),
        "the desktop running these tests has at least one capturable window"
    );

    // Le rectangle englobant les moniteurs de CE poste, calculé et non écrit en dur : une
    // fenêtre qui le couvre entièrement est le fond du bureau, pas une fenêtre d'application.
    let placements = novashot_windows::WindowsCapture::placements().expect("placements");
    let left = placements.iter().map(|hit| hit.x).min().expect("one monitor");
    let top = placements.iter().map(|hit| hit.y).min().expect("one monitor");
    let right = placements
        .iter()
        .map(|hit| hit.x + hit.width as i32)
        .max()
        .expect("one monitor");
    let bottom = placements
        .iter()
        .map(|hit| hit.y + hit.height as i32)
        .max()
        .expect("one monitor");

    for hit in &kept {
        assert!(
            hit.bbox.width > 0 && hit.bbox.height > 0,
            "an empty bbox never survives the filter: {hit:?}"
        );
        let covers_everything = hit.bbox.x <= left
            && hit.bbox.y <= top
            && hit.bbox.x + hit.bbox.width as i32 >= right
            && hit.bbox.y + hit.bbox.height as i32 >= bottom;
        assert!(
            !covers_everything,
            "no kept window spans the whole virtual desktop ({left},{top})-({right},{bottom}) — \
             that would be the wallpaper host or the shell, and hovering bare desktop would \
             light everything up: {hit:?}"
        );
    }
}

/// Une fenêtre déclarée nôtre disparaît de la liste hit-testable. La preuve est prise sur une
/// fenêtre **réelle** de ce bureau, choisie parmi celles qui survivaient, et rejouée pour
/// chacune des cinq classes de propriétaire non capturables.
#[test]
fn a_window_declared_ours_leaves_the_hit_testable_set() {
    let candidates = list_windows(&[]).expect("EnumWindows must answer");
    let kept = hit_testable(&candidates);
    let victim = kept.first().expect("at least one capturable window").id;

    for owner in WindowOwner::all() {
        if owner == WindowOwner::Foreign {
            continue;
        }
        let owned = [(victim.0 as isize, owner)];
        let after = hit_testable(&list_windows(&owned).expect("EnumWindows must answer"));
        assert!(
            !after.iter().any(|hit| hit.id == victim),
            "a window declared {owner:?} is never hit-testable"
        );
    }
}

/// L'exclusion des fenêtres **masquées** (`DWMWA_CLOAKED` — cas des UWP en arrière-plan) est
/// repliée dans le booléen `visible`, donc elle est invisible depuis le cœur : aucun test de
/// valeur ne peut la distinguer d'une fenêtre simplement cachée.
///
/// Cette garde est donc **structurelle**, et c'est tout ce qu'elle prétend : elle dit que la
/// visibilité rapportée est la conjonction des deux lectures de plateforme. Ce qui reste
/// dehors : ce que cette conjonction vaut sur une fenêtre donnée, qu'un bureau sans UWP
/// masquée ne peut pas montrer. Écrite parce que la campagne de mutation du lot 2.3 aurait
/// sinon laissé passer la suppression pure et simple de `!is_cloaked(hwnd)`.
#[test]
fn visibility_is_the_platform_flag_and_the_cloak_together() {
    assert!(
        SOURCE.contains("IsWindowVisible(hwnd).as_bool() && !is_cloaked(hwnd)"),
        "a window DWM hides from the user is not visible, whatever IsWindowVisible says"
    );
    assert!(
        SOURCE.contains("DWMWA_CLOAKED"),
        "the cloak is read through DWMWA_CLOAKED, the attribute the plan names"
    );
}

/// Liste **blanche** des symboles de plateforme que ce module importe. Un lecteur de titre
/// (`GetWindowTextW`…) devrait apparaître ici pour être appelé — et il la ferait tomber, quel
/// que soit son nom, parce que la garde compare l'ensemble entier et non une liste d'interdits.
///
/// Ce qui reste dehors, et qui est dit : un appel écrit en **chemin complet**
/// (`windows::Win32::…::GetWindowTextW(…)`) n'a pas besoin d'import. C'est la garde suivante,
/// une liste noire assumée, qui couvre ce cas-là.
#[test]
fn the_module_imports_exactly_the_platform_symbols_it_needs() {
    let mut imported: Vec<String> = Vec::new();
    for statement in SOURCE.split("use ").skip(1) {
        let statement = match statement.find(';') {
            Some(end) => &statement[..end],
            None => continue,
        };
        if !statement.starts_with("windows") {
            continue;
        }
        for token in statement.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
            if token.is_empty() {
                continue;
            }
            // Segments de chemin, énumérés : ils ne désignent aucune API.
            const PATH: [&str; 9] = [
                "windows",
                "core",
                "Win32",
                "Foundation",
                "Graphics",
                "Dwm",
                "UI",
                "WindowsAndMessaging",
                "System",
            ];
            if PATH.contains(&token) {
                continue;
            }
            imported.push(token.to_string());
        }
    }
    imported.sort();
    imported.dedup();

    assert_eq!(
        imported,
        [
            "BOOL",
            "DWMWA_CLOAKED",
            "DWMWA_EXTENDED_FRAME_BOUNDS",
            "DwmGetWindowAttribute",
            "EnumWindows",
            "GWL_EXSTYLE",
            "GetWindowLongPtrW",
            "HWND",
            "IsIconic",
            "IsWindowVisible",
            "LPARAM",
            "RECT",
            "TRUE",
            "WS_EX_TOOLWINDOW",
        ],
        "the window enumeration imports geometry, visibility and the tool-window flag — and \
         nothing that could read text out of a window"
    );
}

/// Liste **noire**, assumée comme telle : les lectures de titre connues de la plateforme, y
/// compris écrites en chemin complet. L'espace est petit et énumérable (jurisprudence de
/// preuve, règle 1), il n'est pas fermé — un accès écrit autrement passerait, et c'est la
/// garde d'imports ci-dessus qui l'attraperait alors.
#[test]
fn the_module_never_reads_a_window_title_and_never_logs() {
    for reader in [
        "GetWindowText",
        "GetWindowTextW",
        "GetWindowTextA",
        "GetWindowTextLength",
        "InternalGetWindowText",
        ".title()",
        "GetClassName",
    ] {
        assert!(
            !SOURCE.contains(reader),
            "the enumeration must never call {reader}: the title of a window is personal data, \
             and spec 2.3 forbids it in the HUD, the events and the logs"
        );
    }
    for logger in ["println!", "eprintln!", "dbg!", "tracing::", "log::"] {
        assert!(
            !SOURCE.contains(logger),
            "the enumeration writes nothing to the console ({logger}): a log line is one of the \
             three surfaces the spec names"
        );
    }
}
