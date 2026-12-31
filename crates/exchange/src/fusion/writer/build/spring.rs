//! The wire that stays of a round block when only what a coil goes through is kept

use eyre::{Result, bail, ensure};
use feruscad_kernel::trig::hypot;
use feruscad_kernel::{
    Affine, Axis, CompressionSpec, Direction, FaceName, Hand, Solid, SpringEnds, SpringRise,
    SpringShape, SpringWire, Surface, Tolerance, Triangle, compression_spring, v3,
};

use super::super::recipe::{BodyId, Coil, Curve, Recipe, SketchId, Stated};
use super::{END, FIRST_WALL, MadeBy, Numbered, SPECK, START, feature as made_by};

/// A part of the wire
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    /// The flat below, which the block had before
    Bottom,
    /// The flat above, which the block had before
    Top,
    /// Where the wire starts
    Start,
    /// Where it ends
    End,
    /// Its round wall
    Wall,
}

/// The wire of a coil between the two ends of a round block that the coil fits into, and what made
/// each of its faces
///
/// The engine winds the wire and cuts it flat at both ends in one go
pub(super) fn coiled(
    recipe: &Recipe,
    (body, sketch): (BodyId, SketchId),
    coil: &Coil,
    feature: &str,
    facets: Tolerance,
) -> Result<(Solid, Vec<Numbered>)> {
    let low = recipe.plane_of(sketch).map_or(0.0, Stated::value);
    let [across, wire, height] =
        [coil.across, coil.wire, coil.height].map(|size| recipe.length(size).map(|own| own.mm()));
    let (across, wire, height) = (across?, wire?, height?);
    let ground = recipe
        .levels(body)?
        .iter()
        .zip([low, low + height])
        .all(|(a, b)| (a - b).abs() < SPECK);
    ensure!(
        is_inside(
            recipe,
            body,
            coil.at,
            if ground {
                [low, low + height]
            } else {
                [low - wire / 2., low + height + wire / 2.]
            },
            across + wire
        )?,
        "a coil does not fit into the block that it cuts"
    );

    let turns = coil.turns.value();
    let spring = compression_spring(&CompressionSpec {
        wire: SpringWire::Round(wire),
        coil: across,
        shape: SpringShape::Even,
        turns,
        rise: SpringRise::Pitch(height / turns),
        ends: if ground {
            SpringEnds::OpenGround
        } else {
            SpringEnds::Open
        },
        hand: Hand::Right,
        tolerance: facets,
    })?;
    let [x, y] = coil.at;
    let around = Axis {
        through: v3(0.0, 0.0, 0.0),
        direction: Direction::Z,
    };
    let low = if ground {
        low
    } else {
        low - spring.path().at(0.)?.z
    };
    let place = Affine::turn(coil.from, around).then(Affine::shift(v3(x, y, low)));
    let wound = spring.solid()?.moved(place)?;

    let topology = wound.topology()?;
    let mut faces: Vec<(Part, Vec<Triangle>)> = Vec::new();
    for face in topology.faces() {
        let own = match face.surface() {
            Surface::Flat { outward, .. } => match outward.vector().z {
                up if up < SPECK - 1.0 => Part::Bottom,
                up if up > 1.0 - SPECK => Part::Top,
                up if up < 0.0 => Part::Start,
                _ => Part::End,
            },
            _ => Part::Wall,
        };
        match faces.iter_mut().find(|(other, _)| *other == own) {
            Some((_, all)) => all.extend(face.triangles()),
            None => faces.push((own, face.triangles().to_vec())),
        }
    }
    ensure!(
        faces.len() == if ground { 5 } else { 3 },
        "a coil has {} kinds of faces, inconsistent with its ends",
        faces.len()
    );
    let name = |own: Part| {
        let (block, whole) = (
            FaceName::feature(&made_by(body)),
            FaceName::feature(feature),
        );
        match own {
            Part::Bottom => block.start(),
            Part::Top => block.end(),
            Part::Start => whole.start(),
            Part::End => whole.end(),
            Part::Wall => whole.side(0, 1),
        }
    };
    let named: Vec<_> = faces.iter().map(|(own, all)| (name(*own), all)).collect();
    let entries: Vec<_> = named
        .iter()
        .map(|(name, all)| (name, all.as_slice()))
        .collect();
    let wound = wound.with_named_parts(&entries)?;
    let numbers = [
        (Part::Start, START),
        (Part::End, END),
        (Part::Wall, FIRST_WALL),
    ];
    let parts = numbers.map(|(own, number)| Numbered {
        name: name(own),
        by: MadeBy::Own(number),
    });
    Ok((wound, parts.into()))
}

/// Whether the wire of a coil is wholly inside of the wall of a round block that ends where the
/// middle of the wire does
fn is_inside(
    recipe: &Recipe,
    body: BodyId,
    at: [f64; 2],
    levels: [f64; 2],
    wide: f64,
) -> Result<bool> {
    let is_level = recipe
        .levels(body)?
        .iter()
        .zip(levels)
        .enumerate()
        .all(|(i, (a, b))| {
            if i == 0 {
                *a <= b + SPECK
            } else {
                *a >= b - SPECK
            }
        });
    let sketch = recipe.sketch_of_body(body);
    let mut curves = sketch.curves().filter(|(id, _)| !sketch.is_guide(*id));
    let (Some((_, Curve::Circle { center, radius })), None) = (curves.next(), curves.next()) else {
        bail!("a coil cuts a round block");
    };
    let [x, y] = sketch.place(center);
    let off = hypot(x - at[0], y - at[1]);
    Ok(is_level && off + wide / 2.0 < radius.mm())
}
