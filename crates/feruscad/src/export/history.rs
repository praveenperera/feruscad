//! The steps that made a design as text, for programs and agents that go on working with it

use feruscad_files::PartName;
use feruscad_files::graph::{FeatureGraph, RecordedSolid};
use feruscad_kernel::Placement;

use crate::fault::{Fault, FaultCode, Result};
use crate::import::name_of;
use crate::solid::Solid;
use crate::verify::Verified;

/// The steps of a design with what connects them, as JSON
///
/// Every step says where the knowledge about it comes from, and every rule of a sketch too: that two
/// holes are equally wide can be read from the shape, and that somebody wants them so cannot. What
/// nobody knows is listed under `transfers`, such as the steps of an imported solid
#[derive(Clone, Debug)]
pub struct WrittenHistory {
    graph: FeatureGraph,
    text: String,
}

impl WrittenHistory {
    /// The contents, for a file that ends in `.json`
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The steps themselves
    pub fn graph(&self) -> &FeatureGraph {
        &self.graph
    }

    /// How many bodies it has
    pub fn body_count(&self) -> usize {
        self.graph.parts.len()
    }

    /// How many steps all bodies have together
    pub fn step_count(&self) -> usize {
        self.graph.parts.iter().map(|own| own.features.len()).sum()
    }

    /// How many faces nobody can tell the step of
    pub fn nameless_face_count(&self) -> usize {
        let parts = self.graph.parts.iter();
        parts.map(|own| own.nameless_faces()).sum()
    }

    fn of(name: &PartName, bodies: &[(String, Placement, &Solid)]) -> Result<Self> {
        let subject = || format!("history of {name}");
        let solids = bodies.iter().map(|(name, place, solid)| RecordedSolid {
            name,
            place: *place,
            solid: &solid.0,
            history: solid.history(),
        });
        let graph = FeatureGraph::of_solids(&name.to_string(), solids)
            .map_err(|e| Fault::of_inspect(&subject(), e))?;
        let text = graph
            .to_json()
            .map_err(|e| Fault::new(FaultCode::File, subject(), e.to_string()))?;
        Ok(Self { graph, text })
    }
}

impl Verified {
    /// The steps that made each body, with their sizes, sketches and faces, where the parts go
    ///
    /// Refused while a part is missing that somebody made an exception for. It does not say that the
    /// design was checked, since whoever reads it can change it
    pub fn history(&self) -> Result<WrittenHistory> {
        self.set.check_whole()?;
        let mut bodies = Vec::new();
        for entry in self.set.assembly() {
            let piece = entry.piece();
            let place = Placement::new(piece.options.place.0).map_err(|e| {
                let subject = format!("place of {}", piece.name);
                Fault::new(FaultCode::BadPlace, subject, e.to_string())
            })?;
            let is_alone = piece.nominal.len() == 1;
            bodies.extend(piece.nominal.iter().map(|body| {
                let name = if is_alone {
                    piece.name.to_string()
                } else {
                    format!("{}/{}", piece.name, body.name())
                };
                (name, place, body.solid())
            }));
        }
        WrittenHistory::of(&name_of(self.design().name().as_str())?, &bodies)
    }
}

/// The steps of one solid as JSON. [`Verified::history`] has all bodies of a design
///
/// ```
/// use feruscad::{Point3, Solid, mm, write_history};
///
/// # fn main() -> feruscad::Result<()> {
/// let plate = Solid::block(mm(30.0), mm(20.0), mm(4.0), Point3::ORIGIN)?;
/// let hole = Solid::cylinder(mm(3.0), mm(10.0), Point3::new(mm(0.0), mm(0.0), mm(-5.0)))?;
/// let file = write_history("plate", &plate.cut(&hole)?)?;
/// // a box, a cylinder and the cut between them, and all seven faces come from one of them
/// assert_eq!((file.step_count(), file.nameless_face_count()), (3, 0));
/// # Ok(())
/// # }
/// ```
pub fn write_history(name: &str, solid: &Solid) -> Result<WrittenHistory> {
    let bodies = [(name.to_owned(), Placement::STILL, solid)];
    WrittenHistory::of(&name_of(name)?, &bodies)
}
