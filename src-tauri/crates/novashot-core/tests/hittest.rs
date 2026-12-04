//! Lot 2.3 — le filtre hit-test, fonction pure. Oracle : spec § 2.3 et son amendement du
//! 2026-08-24 (septième catégorie d'exclusion).
//!
//! Ce que ce fichier prouve, et ce qu'il laisse dehors :
//!   — l'énumération des exclusions est **fermée à sept** et balayée **une catégorie à la
//!     fois**, jamais « et les autres » ;
//!   — la règle de propriétaire est une **liste blanche** (`WindowOwner::Foreign` seul passe),
//!     donc l'ajout d'une variante est exclu par construction, pas par une liste de noms ;
//!   — l'ordre rendu porte **toute** la politique de z : c'est lui que le front consomme, et
//!     c'est lui que l'index d'un commit adresse ;
//!   — aucune de ces fonctions ne voit un titre : le type d'entrée n'en porte pas.
//!
//! **Ce qui n'est plus ici, et pourquoi.** La correction du plan du 2026-08-24 fait porter au
//! commit un **index** dans la liste gelée, non un point ni un rectangle : `topmost_at` n'a
//! plus de consommateur produit côté Rust, et il a été retiré plutôt que laissé orphelin
//! (RULES §7). Le hit-test de survol vit dans `src/windowmode.ts`, où le pointeur vit, et il y
//! est balayé par `scripts/check-window.mjs` sur les mêmes cas — recouvrement, hors bbox,
//! rectangle vide, bornes semi-ouvertes, origine virtuelle négative.

use novashot_core::{hit_testable, VirtualRect, WindowCandidate, WindowId, WindowOwner, WindowRect};

fn rect(x: i32, y: i32, width: u32, height: u32) -> VirtualRect {
    VirtualRect {
        x,
        y,
        width,
        height,
    }
}

/// Fenêtre étrangère, visible, non minimisée, bbox non vide : le cas capturable.
fn foreign(id: u64, z: u32, bbox: VirtualRect) -> WindowCandidate {
    WindowCandidate {
        id: WindowId(id),
        bbox,
        z,
        owner: WindowOwner::Foreign,
        minimized: false,
        visible: true,
    }
}

/// La liste des propriétaires est **fermée** et se parcourt d'elle-même : `WindowOwner::all()`
/// suit le chaînage `next()`, dont le `match` est exhaustif.
#[test]
fn the_owner_enumeration_is_closed_and_walks_itself() {
    let all = WindowOwner::all();
    assert_eq!(
        all,
        vec![
            WindowOwner::Foreign,
            WindowOwner::NovaShotOverlay,
            WindowOwner::NovaShotWidget,
            WindowOwner::NovaShotMain,
            WindowOwner::NovaShotOther,
            WindowOwner::NotAnApp,
        ],
        "six owners, in declaration order: Foreign plus the five kinds that are never captured"
    );
}

/// Les **sept** catégories d'exclusion de la spec, **une par une**, nommées.
///
/// Chaque cas ne diffère du cas capturable que par la propriété testée : c'est elle, et rien
/// d'autre, qui fait tomber la fenêtre. La septième — les fenêtres du shell qui ne sont pas des
/// applications — vient de l'amendement du 2026-08-24, que la mesure du bureau réel a forcé.
///
/// Le compte est **fermé** : la longueur de la liste est assertée, donc une catégorie retirée
/// fait tomber la garde aussi sûrement qu'une catégorie qui cesserait d'exclure.
#[test]
fn the_seven_excluded_categories_are_swept_one_by_one() {
    let bbox = rect(0, 0, 800, 600);
    let keep = foreign(1, 0, bbox);
    assert_eq!(
        hit_testable(std::slice::from_ref(&keep))
            .iter()
            .map(|hit| hit.id)
            .collect::<Vec<_>>(),
        vec![WindowId(1)],
        "the reference case — a foreign, visible, non-minimized window with a real bbox — is kept"
    );

    let owned = |owner| WindowCandidate {
        owner,
        ..foreign(1, 0, bbox)
    };
    let categories: Vec<(&str, Vec<WindowCandidate>)> = vec![
        ("① overlay NovaShot", vec![owned(WindowOwner::NovaShotOverlay)]),
        ("② widget NovaShot", vec![owned(WindowOwner::NovaShotWidget)]),
        ("③ fenêtre main NovaShot", vec![owned(WindowOwner::NovaShotMain)]),
        (
            "④ fenêtre minimisée",
            vec![WindowCandidate {
                minimized: true,
                ..foreign(1, 0, bbox)
            }],
        ),
        (
            "⑤ fenêtre invisible",
            vec![WindowCandidate {
                visible: false,
                ..foreign(1, 0, bbox)
            }],
        ),
        (
            "⑥ bbox 0×0",
            vec![
                foreign(1, 0, rect(0, 0, 0, 0)),
                foreign(1, 0, rect(0, 0, 0, 600)),
                foreign(1, 0, rect(0, 0, 800, 0)),
            ],
        ),
        (
            "⑦ fenêtre de shell non applicative",
            vec![owned(WindowOwner::NotAnApp)],
        ),
    ];

    assert_eq!(
        categories.len(),
        7,
        "the spec enumerates SEVEN exclusions since the 2026-08-24 amendment: a category removed \
         from this sweep must fail the guard, exactly like a category that stopped excluding"
    );
    for (label, cases) in &categories {
        for candidate in cases {
            assert!(
                hit_testable(std::slice::from_ref(candidate)).is_empty(),
                "a window of category {label} is never hit-testable"
            );
        }
    }
}

/// La variante `NovaShotOther` n'est **pas** une des sept : c'est le **repli sûr** du
/// classement de nos propres surfaces. Elle est exclue elle aussi, et elle est déclarée ici
/// pour qu'on ne la confonde pas avec une catégorie de la spec.
#[test]
fn the_safe_fallback_owner_is_excluded_too_and_is_not_one_of_the_seven() {
    let candidate = WindowCandidate {
        owner: WindowOwner::NovaShotOther,
        ..foreign(1, 0, rect(0, 0, 800, 600))
    };
    assert!(
        hit_testable(&[candidate]).is_empty(),
        "a NovaShot surface we failed to name is still ours, and is still never captured"
    );
}

/// La règle de propriétaire est une **liste blanche** : seul `Foreign` passe. Une variante
/// ajoutée demain est exclue sans que personne ait à l'inscrire quelque part.
#[test]
fn only_a_foreign_owner_survives_the_filter() {
    let bbox = rect(0, 0, 100, 100);
    for owner in WindowOwner::all() {
        let kept = !hit_testable(&[WindowCandidate {
            owner,
            ..foreign(1, 0, bbox)
        }])
        .is_empty();
        assert_eq!(
            kept,
            owner == WindowOwner::Foreign,
            "{owner:?} is capturable if and only if it belongs to another application"
        );
    }
}

/// La liste rendue est ordonnée de l'avant vers l'arrière, et cet ordre porte **deux** rôles :
/// le front y prend « la première qui contient le point », et l'index d'un commit y adresse une
/// fenêtre. Un tri qui bougerait ferait donc cropper une autre fenêtre que celle allumée.
#[test]
fn hit_testable_returns_the_windows_front_to_back() {
    let candidates = vec![
        foreign(1, 7, rect(0, 0, 10, 10)),
        foreign(2, 2, rect(0, 0, 10, 10)),
        foreign(3, 5, rect(0, 0, 10, 10)),
    ];
    let kept = hit_testable(&candidates);
    assert_eq!(
        kept.iter().map(|hit| (hit.id, hit.z)).collect::<Vec<_>>(),
        vec![(WindowId(2), 2), (WindowId(3), 5), (WindowId(1), 7)],
        "sorted by z ascending: rank 0 is the frontmost window"
    );
    assert_eq!(
        kept.iter().map(|hit| hit.bbox).collect::<Vec<_>>(),
        vec![rect(0, 0, 10, 10); 3],
        "the bbox travels unchanged with each kept window"
    );
}

/// À z égal, l'ordre d'énumération de la plateforme est conservé (tri **stable**). Borne
/// déclarée : la plateforme rend un ordre z strict, ce cas ne se produit pas en production, et
/// la règle est écrite plutôt que laissée au hasard de l'itération.
#[test]
fn an_equal_z_keeps_the_platform_order() {
    let kept = hit_testable(&[
        foreign(1, 4, rect(0, 0, 10, 10)),
        foreign(2, 4, rect(0, 0, 10, 10)),
        foreign(3, 4, rect(0, 0, 10, 10)),
    ]);
    assert_eq!(
        kept.iter().map(|hit| hit.id).collect::<Vec<_>>(),
        vec![WindowId(1), WindowId(2), WindowId(3)],
        "a stable sort keeps the enumeration order when z ties, by declaration"
    );
}

/// **0 titre, structurellement** : ni le candidat de plateforme, ni le rectangle rendu au
/// front ne déclarent de champ texte. Liste **blanche** de champs — un champ de plus, quel
/// que soit son nom, fait tomber la garde ; une liste noire (« pas de `title` ») raterait
/// `caption`, `name` ou `text`.
#[test]
fn neither_window_type_declares_a_field_a_title_could_ride_in() {
    let src = include_str!("../src/hittest.rs");
    for (header, want) in [
        (
            "pub struct WindowCandidate {",
            vec!["id", "bbox", "z", "owner", "minimized", "visible"],
        ),
        ("pub struct WindowRect {", vec!["id", "bbox", "z"]),
    ] {
        let start = src
            .find(header)
            .unwrap_or_else(|| panic!("{header} must be declared"))
            + header.len();
        let end = src[start..]
            .find("\n}")
            .unwrap_or_else(|| panic!("{header} must close"))
            + start;
        let fields: Vec<&str> = src[start..end]
            .lines()
            .map(str::trim)
            .filter(|line| !line.starts_with("//"))
            .filter_map(|line| line.strip_prefix("pub "))
            .filter_map(|line| line.split(':').next())
            .collect();
        assert_eq!(
            fields, want,
            "{header} carries geometry, identity and state — nothing that could hold text"
        );
    }
}

/// Le cœur ne résout plus de **point** : c'est l'index qui adresse une fenêtre, et un point
/// n'a plus de chemin vers un commit. La garde est structurelle et **déclarée** : elle épingle
/// l'absence des trois symboles retirés, elle ne ferme pas l'espace des noms qu'un futur
/// hit-test Rust pourrait porter.
#[test]
fn the_core_no_longer_resolves_a_point_to_a_window() {
    let src = include_str!("../src/hittest.rs");
    for retired in ["fn topmost_at", "fn carries", "struct VirtualPoint"] {
        assert!(
            !src.contains(retired),
            "`{retired}` had no production caller once the commit took an index: leaving it \
             would be an orphan (RULES §7). The hover hit-test lives in src/windowmode.ts."
        );
    }
}

/// La borne du filtre, balayée : rien n'entre, rien ne sort.
#[test]
fn an_empty_candidate_list_yields_an_empty_window_list() {
    let kept: Vec<WindowRect> = hit_testable(&[]);
    assert!(kept.is_empty(), "no candidate, no capturable window");
}
