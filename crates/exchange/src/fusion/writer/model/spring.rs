//! A native round Coil intersected with stock. The stock trims the wire only for ground ends.
use super::super::{
    Unsupported,
    formula::{Formula as Expr, Kind},
    recipe::{Coil, Curve, Part, Recipe, Rule, Sketch},
};
use super::{Fit, Milestone, Range};
use eyre::Result;
use feruscad_kernel::{CompressionSpec, Hand, Solid, SpringEnds, SpringShape, SpringWire};

pub(in super::super) fn spring(
    spec: &CompressionSpec,
    pitch: f64,
    solid: Solid,
) -> Result<(Recipe, Milestone)> {
    let ground = match spec.ends {
        SpringEnds::Closed | SpringEnds::ClosedGround => {
            return Err(
                Unsupported("Fusion Coil omits the dead turns of a closed spring".into()).into(),
            );
        }
        SpringEnds::OpenGround => true,
        SpringEnds::Open => false,
    };
    let (SpringWire::Round(diameter), SpringShape::Even, Hand::Right) =
        (spec.wire, spec.shape, spec.hand)
    else {
        return Err(Unsupported(
            "Fusion Coil requires a right-handed cylindrical spring with round wire".into(),
        )
        .into());
    };
    let mut recipe = Recipe::default();
    let mut input = |name, value, kind| -> Result<_> {
        let id = recipe.add_parameter(name, Expr::amount(value, kind)?)?;
        recipe.declare(Expr::Size(id), Range::ABOVE_ZERO)?;
        Ok(id)
    };
    let across = input("coil_diameter", spec.coil, Kind::Length)?;
    let wire = input("wire_diameter", diameter, Kind::Length)?;
    let pitch = input("pitch", pitch, Kind::Length)?;
    let count = input("turns", spec.turns, Kind::Number)?;
    let height = recipe.add_size("coil_height", Expr::Size(count) * Expr::Size(pitch))?;
    let number = |v| Expr::amount(v, Kind::Number);
    let radius = recipe.add_size(
        "stock_radius",
        number(0.5)? * Expr::Size(across) + Expr::Size(wire),
    )?;
    let mut sketch = Sketch::default();
    let center = sketch.point(0., 0.);
    let circle = sketch.curve(Curve::Circle {
        center,
        radius: recipe.length(radius)?,
    });
    sketch.rules([
        Rule::Coincident(Part::Origin, Part::Point(center)),
        Rule::Radius(circle, radius),
    ]);
    let base = recipe.sketch(sketch.clone())?;
    let (plane, start, tall) = if ground {
        (base, None, height)
    } else {
        // The source places the lowest point of an untrimmed end at zero.
        let slope = Expr::Size(pitch) / (number(std::f64::consts::PI)? * Expr::Size(across));
        let factor = recipe.root(number(1.)? + slope.clone() * slope)?;
        let offset = recipe.stated(number(0.5)? * Expr::Size(wire) / factor, Kind::Length)?;
        let plane = recipe.sketch_at(sketch, Some(offset))?;
        let start = recipe.stated(Expr::Size(wire).negated(), Kind::Length)?;
        let tall = recipe.add_size(
            "stock_height",
            Expr::Size(height) + number(3.)? * Expr::Size(wire),
        )?;
        (plane, Some(start), tall)
    };
    let body = recipe.extrude(base, start, tall)?;
    let turns = recipe.stated(Expr::Size(count), Kind::Number)?;
    recipe.coil(
        body,
        plane,
        Coil {
            at: [0., 0.],
            from: 0.,
            across,
            wire,
            height,
            turns,
        },
    )?;
    let stage = Milestone {
        after: recipe.item_count(),
        body,
        stage: 0,
        solid,
        fit: Fit::Exact,
    };
    Ok((recipe, stage))
}

#[cfg(test)]
mod tests {
    use super::super::super::assembly::replay;
    use super::*;
    use feruscad_kernel::{SpringRise, Tolerance, compression_spring};
    #[test]
    fn coil_replay_tracks_each_driver_for_both_end_conditions() -> Result<()> {
        for ends in [SpringEnds::Open, SpringEnds::OpenGround] {
            let spec = CompressionSpec {
                wire: SpringWire::Round(1.2),
                coil: 11.,
                turns: 4.5,
                shape: SpringShape::Even,
                hand: Hand::Right,
                rise: SpringRise::Pitch(3.),
                ends,
                tolerance: Tolerance::STANDARD,
            };
            let source = compression_spring(&spec)?;
            let (recipe, _) = spring(&spec, source.pitch(), source.solid()?)?;
            for (name, value, edited) in [
                (
                    "pitch",
                    4.,
                    CompressionSpec {
                        rise: SpringRise::Pitch(4.),
                        ..spec
                    },
                ),
                (
                    "wire_diameter",
                    1.4,
                    CompressionSpec {
                        wire: SpringWire::Round(1.4),
                        ..spec
                    },
                ),
                ("coil_diameter", 12., CompressionSpec { coil: 12., ..spec }),
                ("turns", 5., CompressionSpec { turns: 5., ..spec }),
            ] {
                let wanted = compression_spring(&edited)?.solid()?;
                let made = replay::solid(&replay::changed(&recipe, name, value)?)?;
                assert!((wanted.volume() - made.volume()).abs() < 1e-6);
                super::super::super::verify::likeness(&wanted, &made)?;
            }
        }
        Ok(())
    }
}
