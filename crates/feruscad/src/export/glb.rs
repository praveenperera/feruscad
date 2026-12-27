//! The finished object for a page, a phone or a renderer

use super::step::Shapes;
use crate::fault::Result;
use crate::group::{Member, RigidGroup};
use crate::import::{StepAssembly, WrittenGlb};
use crate::piece::AssemblyPiece;
use crate::place::Move;
use crate::verify::Verified;

impl Verified {
    /// The finished object as a GLB file, the binary form of glTF 2.0: every part where it goes, with its name and the
    /// colors of its filaments
    ///
    /// It has the parts of [`step_assembly`](Self::step_assembly), and beyond that each
    /// [rigid group](crate::RigidGroup) is a group with its name in the file. Refused while a part is missing that
    /// somebody made an exception for
    pub fn glb(&self) -> Result<WrittenGlb> {
        self.set.check_whole()?;
        let mut shapes = Shapes::default();
        let mut all = StepAssembly::new(self.design().name().as_str())?;
        let groups = self.design().rigid_groups();
        let mut is_there = vec![false; groups.len()];
        for entry in self.set.assembly() {
            let part = entry.piece().item.part();
            // no part is in two groups. One stands where the first of its parts would
            let group = groups
                .iter()
                .position(|g| g.part_names().any(|name| name == part));
            match group {
                None => all = shapes.put(all, entry)?,
                Some(i) if is_there[i] => {}
                Some(i) => {
                    is_there[i] = true;
                    all = all.with_group(self.bound(&groups[i], &mut shapes)?, Move::NONE)?;
                }
            }
        }
        all.write_glb()
    }

    /// A rigid group with its parts. Each of those has its place in the finished object, so the group itself
    /// stays where it is
    fn bound(&self, group: &RigidGroup, shapes: &mut Shapes) -> Result<StepAssembly> {
        let mut out = StepAssembly::new(group.name().as_str())?;
        for member in group.members() {
            out = match member {
                Member::Group(inner) => out.with_group(self.bound(inner, shapes)?, Move::NONE)?,
                Member::Part(part, _) => {
                    let is_of = |e: &AssemblyPiece<'_>| e.piece().item.part() == part.name();
                    let mut pieces = self.set.assembly().filter(is_of);
                    pieces.try_fold(out, |out, entry| shapes.put(out, entry))?
                }
            };
        }
        Ok(out)
    }
}
