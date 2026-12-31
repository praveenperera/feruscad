//! Reads what computes the frame of one side of a joint
//!
//! Fusion never uses a stored frame again. A frame here has the inputs that compute it, and all
//! places where the file repeats it say the same

use eyre::{OptionExt, Result, bail, ensure};

use super::super::super::super::joint::{Along, Frame, Origin};
use super::super::super::bytes::Reader;
use super::super::super::item::{self, Line};
use super::super::super::parameter::Parameter;
use super::super::super::segment::Segment;
use super::super::base::Datums;
use super::super::joint::FRAME_ROLES;
use super::super::layout::Design;
use super::super::records::side::{
    axis_number, read_axis, read_frame, read_settings, read_shown, read_side,
};
use super::super::records::{FRAME, FRAME_SETTINGS, JOINT_ORIGIN, Pose, SIDE};
use super::is_same_pose;

/// One side of a joint
#[derive(Clone, Debug)]
pub struct Side {
    /// What computes its frame, with the names of the sizes
    pub frame: Frame<String>,
    /// Where the file says that the frame is now
    pub at: Pose,
}

/// The body of a record of a kind
fn body<'a>(design: &'a Segment, id: u64, kind: &str, what: &str) -> Result<&'a [u8]> {
    let record = design.get(id)?;
    ensure!(
        design.type_of(record).guid == kind,
        "record {id} is no {what}"
    );
    Ok(&record.body)
}

/// The name of the size that an owner holds, and the size itself
pub fn size(design: &Segment, owner: u64, scope: u64, role: &str) -> Result<Parameter> {
    let own = body(design, owner, item::OWNER.guid(), "owner of a size")?;
    let mut r = Reader::at(own, 8 + 1 + 4);
    ensure!(
        r.reference()? == Some(scope),
        "the owner {owner} belongs to another step"
    );
    let own = Reader::at(own, item::OWNED_SIZE).reference()?;
    let own = Parameter::read(design, own.ok_or_eyre("an owner has no size")?)?;
    ensure!(own.owner == Some(owner), "{} has another owner", own.name);
    ensure!(
        own.role == role,
        "{} is a size {} and not {role}",
        own.name,
        own.role
    );
    Ok(own)
}

impl Side {
    /// Reads a side with a scope in a component
    pub fn read(design: &Segment, scope: u64, component: u64) -> Result<Self> {
        let records = Design::of(design)?;
        let datums = Datums::of(&records, component)?;
        let side = read_side(body(design, scope, SIDE, "side of a joint")?)?;
        let own = read_frame(body(design, side.frame, FRAME, "frame")?)?;
        ensure!(own.scope == scope, "a frame belongs to another side");
        let settings = body(design, own.settings, FRAME_SETTINGS, "setting of a frame")?;
        let settings = read_settings(settings)?;

        let (&point, directions) = own
            .inputs
            .split_first()
            .ok_or_eyre("a frame has no point")?;
        let at = body(design, point, item::HOLE_POINT.guid(), "point of a frame")?;
        let at = item::read_point(at)?;
        ensure!(
            at.geometry == [0.0; 3] && item::read_place(design, at.place)? == datums.point,
            "a frame does not start at the origin of its component"
        );
        let mut parts = vec![point, at.place];
        parts.extend(&own.sizes);
        let axes = match directions {
            [] => None,
            [up, beside] => {
                let up = direction(design, &datums, *up, &mut parts)?;
                Some((up, direction(design, &datums, *beside, &mut parts)?))
            }
            other => bail!("a frame has {} directions", other.len()),
        };
        ensure!(
            side.parts == parts,
            "a side lists other records than its frame uses"
        );

        let frame = match (side.shown, own.sizes.as_slice()) {
            (None, []) => {
                ensure!(
                    axes.is_none() && !own.is_flipped && settings == [false; 3],
                    "a frame without sizes is away from the origin"
                );
                Frame::Plain
            }
            (Some(shown), sizes) => {
                let sizes: &[u64; 4] = sizes.try_into()?;
                ensure!(
                    settings == [true, axes.is_some(), axes.is_some()],
                    "the settings of a frame are {settings:?}"
                );
                let shown_body = body(design, shown, JOINT_ORIGIN, "frame of a component")?;
                let (again, list) = read_shown(shown, shown_body)?;
                ensure!(
                    is_same_pose(&again, &own.at),
                    "a component shows a frame elsewhere"
                );
                ensure!(
                    list == datums.frames && records.read(list)?.links("list")?.contains(&shown),
                    "a component does not list one of its frames"
                );
                let up = match axes {
                    None => Along::Z,
                    Some((up, beside)) if up.beside() == Some(beside) => up,
                    Some(axes) => bail!("a frame has the axes {axes:?}"),
                };
                let mut names = Vec::with_capacity(4);
                for (owner, role) in sizes.iter().zip(FRAME_ROLES) {
                    names.push(size(design, *owner, scope, role)?.name);
                }
                let [x, y, z, turn] = names
                    .try_into()
                    .map_err(|own: Vec<String>| eyre::eyre!("a frame has {} sizes", own.len()))?;
                Frame::Origin(Origin {
                    up,
                    is_flipped: own.is_flipped,
                    turn,
                    shift: [x, y, z],
                })
            }
            (None, sizes) => bail!("the origin of a component has {} sizes", sizes.len()),
        };
        Ok(Self { frame, at: own.at })
    }

    /// Whether it is a step of its own
    pub fn is_step(&self) -> bool {
        matches!(self.frame, Frame::Origin(_))
    }
}

/// The axis of the component that a direction names. Adds its records to those of the side
fn direction(design: &Segment, datums: &Datums, id: u64, parts: &mut Vec<u64>) -> Result<Along> {
    let own = body(design, id, item::HOLE_CARRIER.guid(), "direction")?;
    let own = item::read_axis_direction(own)?;
    let picked = item::read_place(design, own.input.place)?;
    let mut axes = [Along::X, Along::Y].into_iter().zip(datums.axes);
    let axis = axes.find(|(_, record)| *record == picked);
    let (axis, record) = axis.ok_or_eyre("a direction is no x or y axis of its component")?;
    let line = read_axis(&design.get(record)?.body)?;
    ensure!(
        own.axis == axis_number(axis) && own.input.geometry == line && runs_along(&line, axis),
        "a direction does not run along the axis that it names"
    );
    parts.extend([id, own.input.place]);
    Ok(axis)
}

/// Whether a line goes the way of an axis
fn runs_along(line: &Line, axis: Along) -> bool {
    let [x, y, z] = line.along;
    match axis {
        Along::X => x > 0.0 && [y, z] == [0.0; 2],
        Along::Y => y > 0.0 && [x, z] == [0.0; 2],
        Along::Z => z > 0.0 && [x, y] == [0.0; 2],
    }
}
