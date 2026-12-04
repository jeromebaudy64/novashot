//! Composition d'une zone à cheval sur plusieurs moniteurs (lot 2.4).
//!
//! Une zone qui franchit une arête est valide : l'image livrée est la **composition** des
//! crops gelés. L'échelle de sortie est la plus haute des écrans touchés, et les autres parts
//! sont rééchantillonnées à cette échelle — sans quoi le même objet apparaîtrait deux fois
//! plus grand du côté dense de l'arête.
//!
//! **Le rééchantillonnage est le plus proche voisin**, prescrit par le plan : déterministe,
//! testable pixel par pixel, et sans flou sur du texte. À rapport non entier il duplique les
//! lignes inégalement ; c'est une limite déclarée, pas un oubli.
//!
//! **Ce que la composition ne peut pas faire, et qui est remonté au PM.** Le bureau virtuel de
//! Windows est un plan de pixels **physiques** : deux écrans d'échelles différentes y sont
//! contigus en pixels, pas en unités logiques. Un rectangle tracé dans ce plan n'est donc pas
//! un rectangle en unités logiques dès que les échelles diffèrent, et aucune image
//! rectangulaire ne peut à la fois conserver la géométrie **et** uniformiser la densité. La
//! règle appliquée ici est unique et déclarée : chaque part est agrandie **isotropiquement**
//! par `échelle_de_sortie / son_échelle`, et ce qu'aucune part ne couvre reste **noir opaque**.
//!
//! **Où se pose chaque part** (postmortem `docs/postmortem/2026-11-11-zone-a-cheval-ecrans-decales.md`) :
//!
//! - **une seule échelle parmi les parts touchées** : chaque part est posée à sa **place
//!   virtuelle** dans la boîte des parts (`virtual_axis_offsets`), écrans alignés ou non, sans
//!   arrondi. C'est un collage exact ;
//! - **échelles mixtes** : les parts en colonnes et en lignes cumulées
//!   (`cumulative_axis_offsets`, la composition du lot 2.4, inchangée). Pour des écrans
//!   décalés à échelles mixtes, elle pose les parts l'une après l'autre et peut laisser du noir
//!   entre elles ; la règle qui la remplacera n'est pas tranchée (hors périmètre déclaré).

use crate::frame::Frame;
use crate::multi::{clip_to_local, FrozenShot, LocalRect, VirtualRect};

/// One monitor's contribution to a composed capture, already placed in the output grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StitchPiece {
    /// Index of the frozen shot this part is cut from.
    pub shot: usize,
    /// Crop in that monitor's own physical pixels.
    pub local: LocalRect,
    /// Where the part lands in the composed image, and how big it is once resampled.
    pub out: LocalRect,
}

/// Geometry of a composed capture: the canvas, the output density, and one entry per part.
#[derive(Debug, Clone, PartialEq)]
pub struct StitchPlan {
    pub width: u32,
    pub height: u32,
    /// Highest scale among the monitors touched. Every part is resampled to it.
    pub scale: f32,
    pub pieces: Vec<StitchPiece>,
}

/// Geometry of the capture `rect` would deliver, without moving a pixel.
///
/// `None` when `rect` touches no frozen screen. This is the **only** description of the output
/// geometry: [`stitch`] builds its canvas from this very plan, so the size a HUD announces and
/// the size the clipboard receives cannot drift apart.
pub fn stitch_plan(shots: &[FrozenShot], rect: VirtualRect) -> Option<StitchPlan> {
    let parts = parts_of(shots, rect);
    if parts.is_empty() {
        return None;
    }

    let scale = parts
        .iter()
        .map(|part| part.scale)
        .fold(f32::MIN, |best, scale| if scale > best { scale } else { best });

    // Taille de chaque part une fois ramenée à la densité de sortie. Le facteur est le même
    // sur les deux axes : une part n'est jamais déformée.
    let sized: Vec<(usize, u32, u32)> = parts
        .iter()
        .enumerate()
        .map(|(index, part)| {
            let factor = f64::from(scale) / f64::from(part.scale);
            (
                index,
                scaled(part.local.width, factor),
                scaled(part.local.height, factor),
            )
        })
        .collect();

    let starts_x: Vec<i32> = parts.iter().map(|part| part.virtual_x).collect();
    let starts_y: Vec<i32> = parts.iter().map(|part| part.virtual_y).collect();
    let widths: Vec<u32> = sized.iter().map(|(_, width, _)| *width).collect();
    let heights: Vec<u32> = sized.iter().map(|(_, _, height)| *height).collect();

    // La bascule : la place virtuelle ne vaut que si toutes les parts TOUCHÉES (un écran hors
    // de la zone n'y compte pas) ont une seule échelle. Un pixel du plan virtuel y est alors
    // un pixel de sortie : aucun arrondi n'entre en jeu.
    let one_scale = parts.iter().all(|part| part.scale == parts[0].scale);
    let (columns, rows) = if one_scale {
        (
            virtual_axis_offsets(&starts_x, &widths),
            virtual_axis_offsets(&starts_y, &heights),
        )
    } else {
        (
            cumulative_axis_offsets(&starts_x, &widths),
            cumulative_axis_offsets(&starts_y, &heights),
        )
    };

    let pieces: Vec<StitchPiece> = parts
        .iter()
        .enumerate()
        .map(|(index, part)| StitchPiece {
            shot: part.shot,
            local: part.local,
            out: LocalRect {
                x: columns.offsets[index],
                y: rows.offsets[index],
                width: sized[index].1,
                height: sized[index].2,
            },
        })
        .collect();

    Some(StitchPlan {
        width: columns.total,
        height: rows.total,
        scale,
        pieces,
    })
}

/// Size of the image `rect` would deliver: exactly the canvas [`stitch`] builds.
pub fn stitch_size(shots: &[FrozenShot], rect: VirtualRect) -> Option<(u32, u32)> {
    stitch_plan(shots, rect).map(|plan| (plan.width, plan.height))
}

/// Compose `rect` from the frozen shots. `None` when it touches no frozen screen.
///
/// Never captures anything: the frozen set of lot 2.1 is the only source of pixels.
pub fn stitch(shots: &[FrozenShot], rect: VirtualRect) -> Option<Frame> {
    let plan = stitch_plan(shots, rect)?;
    let width = plan.width as usize;
    let height = plan.height as usize;
    // Ce qu'aucune part ne couvre reste noir OPAQUE : un trou transparent traverserait le
    // presse-papiers DIBV5 en pixel indéfini, et un pixel emprunté au voisin serait un mensonge.
    let mut rgba = vec![0u8; width * height * 4];
    for pixel in rgba.chunks_exact_mut(4) {
        pixel[3] = 255;
    }

    for piece in &plan.pieces {
        let source = &shots[piece.shot].frame;
        blit_nearest(&mut rgba, plan.width, piece, source);
    }

    Some(Frame {
        width: plan.width,
        height: plan.height,
        rgba,
    })
}

/// One monitor's share of the traced rect, before it is placed in the output grid.
struct Part {
    shot: usize,
    local: LocalRect,
    virtual_x: i32,
    virtual_y: i32,
    scale: f32,
}

/// The share each frozen shot carries of `rect`, clipped **twice**: to the monitor's placement,
/// then to the frozen `Frame` itself. The second clip matters when a capture came back smaller
/// than the placement announced — the crop must stay cuttable.
fn parts_of(shots: &[FrozenShot], rect: VirtualRect) -> Vec<Part> {
    let mut parts = Vec::new();
    for (shot, frozen) in shots.iter().enumerate() {
        let Some(local) = clip_to_local(rect, &frozen.placement) else {
            continue;
        };
        let Some(local) = clamp_to_frame(local, frozen.frame.width, frozen.frame.height) else {
            continue;
        };
        parts.push(Part {
            shot,
            local,
            virtual_x: frozen.placement.x + local.x as i32,
            virtual_y: frozen.placement.y + local.y as i32,
            scale: frozen.placement.scale,
        });
    }
    parts
}

/// `local` cut down to the frozen buffer. `None` when nothing is left.
fn clamp_to_frame(local: LocalRect, width: u32, height: u32) -> Option<LocalRect> {
    if local.x >= width || local.y >= height {
        return None;
    }
    let clamped = LocalRect {
        x: local.x,
        y: local.y,
        width: local.width.min(width - local.x),
        height: local.height.min(height - local.y),
    };
    if clamped.width == 0 || clamped.height == 0 {
        return None;
    }
    Some(clamped)
}

/// A part's extent scaled to the output density, never below one pixel.
fn scaled(extent: u32, factor: f64) -> u32 {
    let value = (f64::from(extent) * factor).round();
    if value < 1.0 {
        1
    } else {
        value as u32
    }
}

/// Offsets of every part along one axis, plus the total extent of that axis.
struct Axis {
    offsets: Vec<u32>,
    total: u32,
}

/// Lay the parts out along one axis at their **virtual place**: each part starts at its
/// virtual distance from the first start, and the axis ends at the far edge of its farthest
/// part. Only valid when every part has one scale: the distance is then a whole number of
/// output pixels, never rounded.
///
/// Deux écrans côte à côte décalés en y ont des débuts y différents mais se recouvrent en y :
/// cumuler leurs étendues posait le second SOUS le premier. Un trou entre deux écrans reste
/// un trou, noir opaque.
fn virtual_axis_offsets(starts: &[i32], extents: &[u32]) -> Axis {
    let first = starts.iter().copied().min().unwrap_or(0);
    let offsets: Vec<u32> = starts
        .iter()
        .map(|start| {
            u32::try_from(i64::from(*start) - i64::from(first))
                .expect("every start is at or after the first one")
        })
        .collect();
    let total = offsets
        .iter()
        .zip(extents)
        .map(|(offset, extent)| offset + extent)
        .max()
        .unwrap_or(0);
    Axis { offsets, total }
}

/// Lay the parts out along one axis: parts sharing a virtual start share a track, tracks are
/// as wide as their widest part, and each track begins where the previous one ended.
///
/// La composition du lot 2.4, gardée telle quelle pour les échelles mixtes. Les décalages
/// cumulés ne reproduisent les décalages virtuels que pour des pistes contiguës et disjointes :
/// des écrans décalés y sont posés l'un après l'autre, avec du noir entre eux.
fn cumulative_axis_offsets(starts: &[i32], extents: &[u32]) -> Axis {
    let mut tracks: Vec<i32> = starts.to_vec();
    tracks.sort_unstable();
    tracks.dedup();

    let mut sizes = vec![0u32; tracks.len()];
    for (index, start) in starts.iter().enumerate() {
        let track = tracks
            .iter()
            .position(|candidate| candidate == start)
            .expect("every start is a track");
        sizes[track] = sizes[track].max(extents[index]);
    }

    let mut cumulative = Vec::with_capacity(tracks.len());
    let mut total = 0u32;
    for size in &sizes {
        cumulative.push(total);
        total += size;
    }

    let offsets = starts
        .iter()
        .map(|start| {
            let track = tracks
                .iter()
                .position(|candidate| candidate == start)
                .expect("every start is a track");
            cumulative[track]
        })
        .collect();

    Axis { offsets, total }
}

/// Copy one part into the canvas, resampling by **nearest neighbour**.
///
/// Each output pixel takes the source pixel whose index is `out * src / dst` (integer
/// division): at an exact factor of 2, one source pixel fills a 2 × 2 block, which is what the
/// checkerboard test verifies pixel by pixel.
fn blit_nearest(canvas: &mut [u8], canvas_width: u32, piece: &StitchPiece, source: &Frame) {
    let src_stride = source.width as usize * 4;
    for row in 0..piece.out.height {
        let src_row = piece.local.y as usize
            + (u64::from(row) * u64::from(piece.local.height) / u64::from(piece.out.height))
                as usize;
        let dst_row = (piece.out.y + row) as usize;
        for column in 0..piece.out.width {
            let src_column = piece.local.x as usize
                + (u64::from(column) * u64::from(piece.local.width)
                    / u64::from(piece.out.width)) as usize;
            let src = src_row * src_stride + src_column * 4;
            let dst = (dst_row * canvas_width as usize + (piece.out.x + column) as usize) * 4;
            canvas[dst..dst + 4].copy_from_slice(&source.rgba[src..src + 4]);
        }
    }
}
