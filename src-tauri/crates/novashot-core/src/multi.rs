//! Virtual desktop: freeze every monitor, then map virtual pixels back to one monitor.
//!
//! Le référentiel de tracé est le bureau virtuel : px physiques, origine au coin haut-gauche
//! du rectangle englobant tous les moniteurs. Chaque overlay convertit local → virtuel en
//! ajoutant sa propre origine.

use crate::capture::Capture;
use crate::frame::Frame;
use crate::orchestrate::OrchestrateError;

/// Physical placement of one monitor inside the virtual desktop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub monitor: crate::geom::MonitorId,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

/// Rectangle in virtual physical pixels. `x` and `y` are signed: a monitor may sit
/// left of or above the primary one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VirtualRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Rectangle in one monitor's own physical pixels, ready for [`Frame::crop`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// One frozen monitor: its capture, kept in memory. No file is written to show it: the
/// overlays receive the raw RGBA, and only a validation encodes a PNG.
#[derive(Debug, Clone, PartialEq)]
pub struct FrozenShot {
    pub placement: Placement,
    pub frame: Frame,
}

/// Freeze every monitor, then run `show` **once**, after the last capture, handing it the
/// frozen set. Full-screen capture is the only `Capture` call of the whole session: the frozen
/// set is then the single source of pixels.
///
/// Nothing is encoded or written here — the function has no file service to call — so the
/// time from the press to the overlays carries no PNG. `show` owns the shots: it can pose them
/// where the overlays will read them **before** it raises any.
pub fn freeze_all_then_show<C, S>(
    capture: &C,
    placements: &[Placement],
    show: S,
) -> Result<(), OrchestrateError>
where
    C: Capture + Sync,
    S: FnOnce(Vec<FrozenShot>) -> Result<(), OrchestrateError>,
{
    // Captures en parallèle, puis `show` — les N gels précèdent tout affichage.
    let frames: Vec<Result<Frame, crate::CaptureError>> = std::thread::scope(|scope| {
        let mut joins = Vec::with_capacity(placements.len());
        for placement in placements {
            joins.push(scope.spawn(move || capture.capture_screen(placement.monitor)));
        }
        joins
            .into_iter()
            .map(|join| {
                join.join()
                    .unwrap_or_else(|_| Err(crate::CaptureError("capture thread panicked".into())))
            })
            .collect()
    });

    let mut shots: Vec<FrozenShot> = Vec::with_capacity(placements.len());
    for (placement, frame) in placements.iter().zip(frames) {
        shots.push(FrozenShot {
            placement: *placement,
            frame: frame?,
        });
    }
    show(shots)
}

/// Session rank of each monitor, in list order: the primary screen ranks **1**, the others are
/// numbered from 2 in the order the platform lists them (lot 2.2, spec amendment 2026-08-24).
///
/// The rank is the only designation the HUD ever shows — never a hardware model, never a label
/// the OS or the user chose. It is a plain ordinal, so it reveals nothing.
///
/// `primary` is the index of the main display. Repli **déclaré** : absent ou hors bornes, le
/// premier écran listé tient le rang 1 — le rang est cosmétique, il ne décide d'aucune capture.
pub fn screen_ranks(count: usize, primary: Option<usize>) -> Vec<u32> {
    let main = primary.filter(|index| *index < count).unwrap_or(0);
    let mut ranks = Vec::with_capacity(count);
    let mut next = 2u32;
    for index in 0..count {
        if index == main {
            ranks.push(1);
        } else {
            ranks.push(next);
            next += 1;
        }
    }
    ranks
}

/// Index of the frozen shot whose monitor is `cursor`, with the rect covering its **whole**
/// frame — this is how `⏎` resolves (lot 2.2).
///
/// The screen taken is the one carrying the pointer, never the focused webview: the keyboard
/// only ever reaches one overlay, and nothing says it is the one under the cursor. The rect
/// measures the frozen `Frame`, not the placement, so [`Frame::crop`] can always cut it.
/// `None` when no shot belongs to `cursor`, or when its frame is empty.
pub fn whole_shot_at(
    shots: &[FrozenShot],
    cursor: crate::geom::MonitorId,
) -> Option<(usize, LocalRect)> {
    let index = shots
        .iter()
        .position(|shot| shot.placement.monitor == cursor)?;
    let frame = &shots[index].frame;
    if frame.width < 1 || frame.height < 1 {
        return None;
    }
    Some((
        index,
        LocalRect {
            x: 0,
            y: 0,
            width: frame.width,
            height: frame.height,
        },
    ))
}

/// Which frozen screen the widget lands on for a capture of `rect`: the one carrying the
/// **largest number of pixels** of it. `None` when the rect touches no frozen screen.
///
/// **Égalité exacte** : c'est le moniteur qui porte le curseur au relâchement qui l'emporte
/// (spec § 2.4). Si ce moniteur ne porte aucun pixel de la zone — curseur ailleurs, ou absent —
/// le repli **déclaré** est le premier écran gelé, pour que le résultat ne dépende jamais de
/// l'ordre d'itération. Le curseur ne renverse jamais une majorité franche : il ne départage.
///
/// Lot 2.4 remplace `best_shot_for` : celui-ci rendait la **part** portée par l'écran
/// majoritaire, ce qui servait à *rogner* une bbox à cheval. Rogner n'est plus le
/// comportement — la zone est composée —, et deux implémentations du même choix d'écran
/// seraient exactement ce que la jurisprudence de preuve (règle 3) demande d'éviter.
pub fn widget_shot_for(
    shots: &[FrozenShot],
    rect: VirtualRect,
    cursor: Option<crate::geom::MonitorId>,
) -> Option<usize> {
    let shares: Vec<(usize, u64)> = shots
        .iter()
        .enumerate()
        .filter_map(|(index, shot)| {
            clip_to_local(rect, &shot.placement)
                .map(|local| (index, u64::from(local.width) * u64::from(local.height)))
        })
        .collect();
    let best = shares.iter().map(|(_, area)| *area).max()?;
    let tied: Vec<usize> = shares
        .iter()
        .filter(|(_, area)| *area == best)
        .map(|(index, _)| *index)
        .collect();
    if tied.len() > 1 {
        if let Some(under_cursor) = cursor.and_then(|monitor| {
            tied.iter()
                .copied()
                .find(|index| shots[*index].placement.monitor == monitor)
        }) {
            return Some(under_cursor);
        }
    }
    tied.first().copied()
}

/// The part of `rect` that falls on `placement`, in that monitor's local pixels.
/// `None` when the intersection is empty: a zone on B never crops the frame of A.
pub fn clip_to_local(rect: VirtualRect, placement: &Placement) -> Option<LocalRect> {
    let rect_right = i64::from(rect.x) + i64::from(rect.width);
    let rect_bottom = i64::from(rect.y) + i64::from(rect.height);
    let mon_left = i64::from(placement.x);
    let mon_top = i64::from(placement.y);
    let mon_right = mon_left + i64::from(placement.width);
    let mon_bottom = mon_top + i64::from(placement.height);

    let left = i64::from(rect.x).max(mon_left);
    let top = i64::from(rect.y).max(mon_top);
    let right = rect_right.min(mon_right);
    let bottom = rect_bottom.min(mon_bottom);
    if right <= left || bottom <= top {
        return None;
    }
    Some(LocalRect {
        x: (left - mon_left) as u32,
        y: (top - mon_top) as u32,
        width: (right - left) as u32,
        height: (bottom - top) as u32,
    })
}
