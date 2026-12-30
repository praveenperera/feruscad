//! Whether all parts of an assembly keep their distance

use feruscad_kernel::{Assembly, ClearanceError};

use super::super::{Formula, Key, PlannedBody, Rebuilt};
use super::text;

impl Rebuilt {
    pub(super) fn clearance_of_all(
        &self,
        members: &[Key],
        tools: &[PlannedBody],
        least: &Formula,
        touching: &[[Key; 2]],
    ) -> Result<(), String> {
        let least = self.length(least)?;
        // a name of a part can have letters that a node cannot have
        let node = |row: usize| format!("part-{row}");
        let mut all = Assembly::new("all").map_err(text)?;
        let parameters = self.model().parameters();
        let placed = members
            .iter()
            .map(|name| self.whole(name).map(|own| own.solid));
        let made = tools.iter().map(|own| {
            let made = own.built("a clearance", parameters).map_err(text)?;
            Ok(made.solid)
        });
        for (row, solid) in placed.chain(made).enumerate() {
            let own = Assembly::new(&node(row)).map_err(text)?;
            all = all.with_child(own.with_shape(solid?)).map_err(text)?;
        }
        let names = || members.iter().chain(tools.iter().map(|own| &own.name));
        let node_of = |name: &Key| {
            let row = names().position(|own| own == name);
            row.map(node)
                .ok_or_else(|| format!("{name} is not one of the parts that keep a clearance"))
        };
        let pairs = touching
            .iter()
            .map(|[a, b]| Ok([node_of(a)?, node_of(b)?]))
            .collect::<Result<Vec<_>, String>>()?;
        let pairs: Vec<_> = pairs
            .iter()
            .map(|pair| pair.each_ref().map(String::as_str))
            .collect();
        let known = |own: String| {
            let rows = names().enumerate();
            let mut found = rows.filter(|(row, _)| node(*row) == own);
            found.next().map_or(own, |(_, name)| name.to_string())
        };
        all.check_clearance(least, &pairs)
            .map_err(|error| match error {
                ClearanceError::Collision {
                    first,
                    second,
                    volume,
                } => text(ClearanceError::Collision {
                    first: known(first),
                    second: known(second),
                    volume,
                }),
                ClearanceError::TooClose { first, second, gap } => format!(
                    "{}, and {least} mm are needed",
                    ClearanceError::TooClose {
                        first: known(first),
                        second: known(second),
                        gap,
                    }
                ),
                ClearanceError::Contact { first, second } => text(ClearanceError::Contact {
                    first: known(first),
                    second: known(second),
                }),
                other => text(other),
            })
    }
}
