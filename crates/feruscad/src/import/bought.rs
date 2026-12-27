//! Parts of other makers, from STEP files

use std::sync::Arc;

use feruscad_files::{
    self as files, LostBody, MOST_EDGE_GAP, NoSuchBody, PartName, StepCopy, StepFault, StepId,
    StepReference, StepShape,
};
use feruscad_kernel::{Tolerance, TrimmedError, TrimmedErrorKind};
use feruscad_units::Length;

use super::refused;
use super::step::StepAssembly;
use crate::bounds::Bounds3;
use crate::fault::{Fault, FaultCode, FaultPlace, InStep, Result, coded};
use crate::painted::Painted;
use crate::place::Move;
use crate::solid::Solid;

/// The bodies of a STEP file, such as a motor or a bearing that a part goes around
///
/// Lengths are in millimeters, whatever unit the file has. A plain face keeps its exact surface, so
/// a bore of 22 mm is found and measured as 22 mm
#[derive(Clone, Debug)]
pub struct StepFile(Arc<files::StepModel>);

/// One body of a STEP file. An assembly can have it at several places
///
/// A body that cannot be read is here too, and [`solid`](Self::solid) says why
#[derive(Clone, Debug)]
pub struct StepBody {
    model: Arc<files::StepModel>,
    row: usize,
}

impl StepFile {
    /// Reads AP203, AP214 and AP242
    ///
    /// Fails when the file itself is damaged or has no body. One bad body does not stop the others
    pub fn read(bytes: &[u8]) -> Result<Self> {
        let model = files::read_step(bytes, Tolerance::STANDARD);
        Ok(Self(Arc::new(model.map_err(|e| refused("STEP file", e))?)))
    }

    /// Every body once, in the order of the assembly. There is at least one
    pub fn bodies(&self) -> impl ExactSizeIterator<Item = StepBody> {
        (0..self.0.bodies.len()).map(|row| self.at(row))
    }

    fn at(&self, row: usize) -> StepBody {
        StepBody {
            model: Arc::clone(&self.0),
            row,
        }
    }

    /// The body with this name, with this number in the [`listing`](Self::listing), or with this
    /// part of a name that no other body has
    pub fn body(&self, asked: &str) -> Result<StepBody> {
        Ok(self.at(self.find(asked)?.row()))
    }

    fn find(&self, asked: &str) -> Result<files::BodyNumber> {
        self.0.find_body(asked).map_err(|e| {
            let (code, hint) = match e {
                NoSuchBody::Unknown { .. } => (
                    FaultCode::NotFound,
                    "take one of the names that the file has",
                ),
                NoSuchBody::Several { .. } => (FaultCode::Several, "give the whole name"),
            };
            Fault::new(code, "STEP file", e.to_string()).hint(hint)
        })
    }

    /// Every body at each of its places
    ///
    /// Fails with the first one that cannot be read, so that nothing is left out in silence. Ask
    /// each of the [`bodies`](Self::bodies) to go on without it
    pub fn solids(&self) -> Result<Vec<Solid>> {
        let placed: Vec<Vec<Solid>> = self.bodies().map(|b| b.placed()).collect::<Result<_>>()?;
        Ok(placed.concat())
    }

    /// The bodies that cannot be read, each with the reason. Empty when nothing is missing
    pub fn lost(&self) -> Vec<LostBody> {
        self.0.lost()
    }

    /// Points, lines and axes that were drawn beside the bodies. No solid is missing with them
    pub fn references(&self) -> &[StepReference] {
        &self.0.references
    }

    /// The file as one that has the shape of every body, to change some of it and write it again
    ///
    /// Fails with the names and reasons of all bodies that cannot be read, so that no file passes
    /// for the whole with a part missing
    pub fn whole(&self) -> Result<WholeStepFile> {
        let whole = self.0.whole().map_err(|e| {
            let first = e.lost.first().map(|own| unread(&own.fault));
            let code = first.map_or(FaultCode::UnreadContent, |own| own.code);
            Fault::new(code, "STEP file", e.to_string()).hint(
                "ask the maker for another export of these bodies, or take each `body` that you need",
            )
        })?;
        let bodies = whole.bodies().iter().map(|own| WholeBody {
            name: own.name.to_owned(),
            definition: own.definition.clone(),
            copies: own
                .copies
                .iter()
                .map(|told| WholeCopy {
                    told: told.clone(),
                    edit: None,
                })
                .collect(),
            shape: Painted::imported(own.painted.clone()),
        });
        Ok(WholeStepFile {
            bodies: bodies.collect(),
        })
    }

    /// How long one unit of the file is, as its first body with a unit says. All that comes out is
    /// in millimeters already
    pub fn unit(&self) -> Option<Length> {
        self.0.unit.map(Length::mm)
    }

    /// What is in the file, in under 4,000 letters for a person or an agent: bodies with their
    /// sizes, holes, shafts and flats, the largest first
    ///
    /// Bodies that cannot be read come at the top, and what found no room is counted in the last
    /// line. `file` is the name in the first line
    pub fn listing(&self, file: &str) -> String {
        self.0.listing(file)
    }

    /// The same about one body, which [`body`](Self::body) would find, with more of its details
    pub fn listing_of(&self, file: &str, asked: &str) -> Result<String> {
        Ok(self.0.listing_of(file, self.find(asked)?))
    }
}

/// A STEP file that has the shape of every body, with changes to some of them
///
/// [`assembly`](Self::assembly) writes all of it again, with the names, colors and places of the
/// file, and with the [ids](StepId) of its parts and copies. What the format has beyond that is not
/// in it: groups, notes, tolerances and the points and lines beside the bodies
///
/// A change goes to all copies of a body with [`with`](Self::with), or to one with
/// [`with_copy`](Self::with_copy). The last call wins, so `with` also replaces what an earlier
/// `with_copy` put at one place. [`with_other_copies`](Self::with_other_copies) leaves such places
/// alone
///
/// ```
/// use feruscad::{Solid, StepAssembly, StepFile, mm};
///
/// # fn main() -> feruscad::Result<()> {
/// let plate = Solid::block(mm(30.0), mm(20.0), mm(4.0), (mm(0.0), mm(0.0), mm(2.0)))?;
/// let bought = StepAssembly::new("bought")?.with("plate", &plate)?.write()?;
///
/// let whole = StepFile::read(bought.text().as_bytes())?.whole()?;
/// let drill = Solid::cylinder(mm(3.0), mm(8.0), (mm(0.0), mm(0.0), mm(-2.0)))?;
/// let drilled = whole.solid("plate")?.cut(&drill)?;
/// let file = whole.with("plate", &drilled)?.assembly("changed")?.write()?;
/// assert_eq!((file.body_count(), file.face_count()), (1, 7));
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug)]
pub struct WholeStepFile {
    bodies: Vec<WholeBody>,
}

#[derive(Clone, Debug)]
struct WholeBody {
    name: String,
    definition: StepId,
    shape: Painted,
    copies: Vec<WholeCopy>,
}

/// One copy of a body in a [`WholeStepFile`]
#[derive(Clone, Debug)]
pub struct WholeCopy {
    told: StepCopy,
    /// What is there instead of the shape of all copies
    edit: Option<Painted>,
}

impl WholeCopy {
    /// What the file calls this copy
    pub fn id(&self) -> &StepId {
        &self.told.id
    }

    /// Where the assembly puts it
    pub fn place(&self) -> Move {
        Move(self.told.place.map())
    }

    /// Whether it has a solid of its own, which the other copies do not have
    pub fn has_own_solid(&self) -> bool {
        self.edit.is_some()
    }
}

impl WholeStepFile {
    /// The names of the bodies, in the order of the assembly
    pub fn names(&self) -> impl ExactSizeIterator<Item = &str> {
        self.bodies.iter().map(|own| own.name.as_str())
    }

    fn row(&self, name: &str) -> Result<usize> {
        let found = self.bodies.iter().position(|own| own.name == name);
        found.ok_or_else(|| {
            let names: Vec<&str> = self.names().take(20).collect();
            let reason = format!("no body has this name. There are: {}", names.join(", "));
            Fault::new(FaultCode::NotFound, format!("{name:?}"), reason)
                .hint("take one of the names that the file has")
        })
    }

    /// The solid that all copies of a body without one of their own have, where it was drawn, for a
    /// change
    pub fn solid(&self, name: &str) -> Result<Solid> {
        Ok(self.bodies[self.row(name)?].shape.solid())
    }

    /// What the file calls a body. It stays with the body through all changes
    pub fn definition(&self, name: &str) -> Result<&StepId> {
        Ok(&self.bodies[self.row(name)?].definition)
    }

    /// The copies of a body, in the order that [`with_copy`](Self::with_copy) counts them
    pub fn copies(&self, name: &str) -> Result<&[WholeCopy]> {
        Ok(&self.bodies[self.row(name)?].copies)
    }

    /// The file with another solid for a body, at all of its places. It keeps the color of the body
    ///
    /// This holds for every copy, also for one that [`with_copy`](Self::with_copy) changed before
    pub fn with(mut self, name: &str, solid: &Solid) -> Result<Self> {
        let row = self.row(name)?;
        let own = &mut self.bodies[row];
        own.shape = in_color_of(&own.shape, solid);
        for copy in &mut own.copies {
            copy.edit = None;
        }
        Ok(self)
    }

    /// The file with another solid for the copies of a body that have none of their own yet
    ///
    /// Fails when [`with_copy`](Self::with_copy) changed all of them, as nothing would be different
    pub fn with_other_copies(mut self, name: &str, solid: &Solid) -> Result<Self> {
        let row = self.row(name)?;
        let own = &mut self.bodies[row];
        if own.copies.iter().all(WholeCopy::has_own_solid) {
            let reason = "every copy has a solid of its own already";
            return Err(Fault::new(FaultCode::NotFound, format!("{name:?}"), reason)
                .hint("replace the solid at all places with `with`"));
        }
        own.shape = in_color_of(&own.shape, solid);
        Ok(self)
    }

    /// The file with another solid for one copy of a body, counted from 1 in the order of its
    /// places. The other copies stay as they are
    ///
    /// In the file it becomes a part of its own, with the id of the body and that of the copy
    pub fn with_copy(mut self, name: &str, copy: usize, solid: &Solid) -> Result<Self> {
        let row = self.row(name)?;
        let own = &mut self.bodies[row];
        let count = own.copies.len();
        let painted = in_color_of(&own.shape, solid);
        let place = copy.checked_sub(1).and_then(|at| own.copies.get_mut(at));
        let Some(place) = place else {
            let reason = format!("there is no copy {copy}, as it has {count}");
            return Err(Fault::new(FaultCode::NotFound, format!("{name:?}"), reason)
                .hint("count the copies from 1"));
        };
        place.edit = Some(painted);
        Ok(self)
    }

    /// Every body at its places with its name, color and ids, for a new file. Copies that nobody
    /// changed stay copies of one shape. A name that is too long for a part is cut after 60 bytes
    pub fn assembly(&self, name: &str) -> Result<StepAssembly> {
        let mut out = StepAssembly::new(name)?;
        for own in &self.bodies {
            let name = short_name(&own.name);
            let kept = own.copies.iter().filter(|copy| !copy.has_own_solid());
            let kept: Vec<StepCopy> = kept.map(|copy| copy.told.clone()).collect();
            if !kept.is_empty() {
                out = out.with_kept(&name, own.shape.clone(), own.definition.clone(), kept)?;
            }
            for copy in &own.copies {
                if let Some(edit) = &copy.edit {
                    let id = own.definition.changed_at(copy.id());
                    out = out.with_kept(&name, edit.clone(), id, vec![copy.told.clone()])?;
                }
            }
        }
        Ok(out)
    }
}

/// A name of another program as one that a part can have
fn short_name(name: &str) -> String {
    let plain = |c: char| if c.is_control() { ' ' } else { c };
    let mut out = String::new();
    for c in name.trim().chars().map(plain) {
        if out.len() + c.len_utf8() > PartName::MOST_BYTES {
            break;
        }
        out.push(c);
    }
    let kept = out.trim_end_matches(['\\', ' ']);
    if kept.is_empty() { "body" } else { kept }.to_owned()
}

/// The solid in the color of another one
fn in_color_of(own: &Painted, solid: &Solid) -> Painted {
    let painted = solid.painted();
    match own.color() {
        Some(color) => painted.with_color(color),
        None => painted,
    }
}

impl StepBody {
    fn own(&self) -> &files::StepBody {
        &self.model.bodies[self.row]
    }

    fn subject(&self) -> String {
        match self.name() {
            "" => format!("body {} of the STEP file", self.row + 1),
            name => format!("body {name} of the STEP file"),
        }
    }

    fn shape(&self) -> Result<&StepShape> {
        let shape = self.own().shape.as_ref();
        shape.map_err(|e| unread(e).about(self.subject()))
    }

    /// The name of the part in the file, with a number behind it where several bodies would have
    /// the same
    pub fn name(&self) -> &str {
        &self.own().name
    }

    /// What the file calls the part, which stays when its name or its shape changes
    pub fn definition(&self) -> &StepId {
        &self.own().definition
    }

    /// What the file calls each copy, in the order of the [`places`](Self::places)
    pub fn copy_ids(&self) -> impl ExactSizeIterator<Item = &StepId> {
        self.own().copies.iter().map(|own| &own.id)
    }

    /// The solid where it was drawn. [`placed`](Self::placed) has it where the assembly puts it
    pub fn solid(&self) -> Result<Solid> {
        Ok(self.painted()?.solid())
    }

    /// The solid with the color that the file gives it, where it was drawn
    pub fn painted(&self) -> Result<Painted> {
        Ok(Painted::imported(self.shape()?.painted.clone()))
    }

    /// Where the assembly puts it, once for each copy
    pub fn places(&self) -> Vec<Move> {
        self.own().places().map(|p| Move(p.map())).collect()
    }

    /// The solid at each of its places
    pub fn placed(&self) -> Result<Vec<Solid>> {
        let solid = &self.shape()?.painted.solid();
        let moved = self.own().places().map(|p| solid.moved(p.map()));
        moved
            .map(|s| s.map(Solid::imported).step(&self.subject()))
            .collect()
    }

    /// How far its edges miss the surfaces beside them at most. The files of makers are often a
    /// little off
    pub fn off(&self) -> Result<Length> {
        Ok(Length::mm(self.shape()?.off))
    }

    /// The box around its edges where it was drawn, also for a body that cannot be read. A round
    /// side can reach beyond it. `None` when not all of its edges could be read
    pub fn span(&self) -> Option<Bounds3> {
        self.own().span.map(Bounds3)
    }
}

/// Says why there is no solid of a body, and what helps
fn unread(e: &StepFault) -> Fault {
    let new = |code| Fault::new(code, "body", e.to_string());
    match e {
        StepFault::Surface { .. } | StepFault::Curve { .. } => new(FaultCode::UnreadContent)
            .hint("leave room for the box around its edges, or ask the maker for a mesh"),
        StepFault::Loose { .. } => {
            new(FaultCode::UnreadContent).hint("export the part as a solid and not as surfaces")
        }
        StepFault::Apart { gap } => new(FaultCode::BadFile)
            .measured(Length::mm(*gap), Length::mm(MOST_EDGE_GAP))
            .hint("ask the maker for another export, since the file contradicts itself"),
        StepFault::BadPlace => new(FaultCode::BadPlace)
            .hint("export the stretched or mirrored body as a part of its own"),
        StepFault::Nested => new(FaultCode::Undecided)
            .hint("export the part as a solid, so that the file says which surface is a hollow"),
        StepFault::Broken(e) => broken(*e),
        StepFault::Damaged(e) => refused("body", e.clone()),
    }
}

fn broken(e: TrimmedError) -> Fault {
    let (code, hint) = match e.kind {
        TrimmedErrorKind::Shape(kind) => coded(kind),
        TrimmedErrorKind::Tangled => (FaultCode::Tangled, None),
        TrimmedErrorKind::OpenEdge => (FaultCode::OpenSurface, None),
        TrimmedErrorKind::EitherSide { .. } => (FaultCode::Undecided, None),
        _ => (FaultCode::BadFile, None),
    };
    let fault = Fault::new(
        code,
        "body",
        format!("its faces do not make a solid: {}", e.kind),
    );
    let fault = match e.place {
        Some(p) => fault.at(FaultPlace::Space(p.into())),
        None => fault,
    };
    fault.hint(
        hint.unwrap_or("repair the body in a CAD program, or ask the maker for another export"),
    )
}
