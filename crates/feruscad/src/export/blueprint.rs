//! The finished object as a flat drawing

use crate::blueprint::Blueprint;
use crate::fault::{Fault, FaultCode, Result};
use crate::piece::Piece;
use crate::place::Plane;
use crate::verify::Verified;

/// How a flat drawing of a design looks at its parts
///
/// The plane lies in the finished object, and its x and y are those of the drawing
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BlueprintView {
    /// Their outlines, as somebody sees them who looks at the plane from the front
    Outline(Plane),
    /// What the plane cuts of them. Parts that it misses are left out
    Section(Plane),
}

impl Verified {
    /// The parts that print as a flat drawing with a layer for each, where they lie in the finished
    /// object
    ///
    /// A layer has the name of its part. A part with several bodies has one for each, such as
    /// `sign.bar`, and holes are on a layer such as `sign--holes` or `sign.bar--holes`. A part or a
    /// body has neither a dot nor two dashes in its name, so no two layers of a design can have one
    /// name. The drawing has the sizes of the design, without what a relief takes off the first layer
    /// of a print.
    ///
    /// `only` names the parts to draw, or pieces of split ones, and without any it is all of them. Reference parts
    /// are left out, as nobody makes them. Fails when the plane cuts nothing, and refused while a part
    /// is missing that somebody made an exception for
    pub fn blueprint(&self, view: BlueprintView, only: &[&str]) -> Result<Blueprint> {
        self.set.check_whole()?;
        let pieces = self.set.printed_pieces();
        // the name of a split part stands for all of its pieces
        let is_meant =
            |p: &Piece, name: &str| p.name.as_str() == name || p.item.part().as_str() == name;
        if let Some(name) = only.iter().find(|n| !pieces.iter().any(|p| is_meant(p, n))) {
            let names: Vec<&str> = pieces.iter().map(|p| p.name.as_str()).collect();
            let reason = "no printed part has this name";
            return Err(Fault::new(FaultCode::UnknownPart, *name, reason)
                .hint(format!("take one of: {}", names.join(", "))));
        }
        let title = self.design().name().as_str();
        let mut all = Blueprint::new(title)?;
        for piece in pieces {
            let name = piece.name.as_str();
            if !only.is_empty() && !only.iter().any(|n| is_meant(piece, n)) {
                continue;
            }
            for body in &piece.nominal {
                let placed = body.solid().moved(piece.options.place)?;
                let seen = match view {
                    BlueprintView::Outline(plane) => Some(placed.projection(plane)?),
                    BlueprintView::Section(plane) => placed.cross_section(plane)?,
                };
                let Some(seen) = seen else {
                    continue;
                };
                all = match piece.nominal[..] {
                    [_] => all.with_view(name, &seen)?,
                    // no name of a part has a dot, so this is never that of another part
                    _ => all.with_view(&format!("{name}.{}", body.name().as_str()), &seen)?,
                };
            }
        }
        if all.layer_names().next().is_none() {
            let reason = "the plane cuts none of the parts";
            return Err(Fault::new(
                FaultCode::NothingLeft,
                format!("section of {title}"),
                reason,
            )
            .hint("move the plane into the parts"));
        }
        Ok(all)
    }
}
