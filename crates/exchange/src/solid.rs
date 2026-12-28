//! Keep exact geometry and placement together until target encoding

use crate::select::{Boundary, SolidPart};
use crate::{ExactBody, Outcome, Refusal, Transfer, inventor, plan::encoding};

#[derive(Debug)]
pub(super) struct Ipt<'a> {
    pub body: &'a ExactBody,
    pub world: feruscad_kernel::Placement,
    pub occurrence: &'a str,
}

impl<'a> Ipt<'a> {
    pub fn new(parts: &[SolidPart<'a>], transfers: &mut Vec<Transfer>) -> Result<Self, Refusal> {
        let one = || Refusal::OneSolidRequired {
            remedy: "Run feruscad inspect <file> and pass --select <id> for one occurrence",
        };
        let [part] = parts else {
            return Err(one());
        };
        let &[(occurrence, world)] = part.places.as_slice() else {
            return Err(one());
        };
        let body = match part.boundary {
            Boundary::Step(source) => source.for_solid(part.shape.solid())?,
            Boundary::Exact(body) => body,
            #[cfg(feature = "solidworks")]
            Boundary::Solidworks(body) => body.for_ipt().map_err(encoding)?,
            Boundary::Unavailable => return Err(Refusal::UnsupportedPair),
        };
        inventor::supported(body).map_err(encoding)?;
        transfers.extend(inventor::notices(Outcome::Translated));
        transfers.push(
            Transfer::imported(occurrence, "name", Outcome::Unsupported, "ipt_name_omitted")
                .detail(format!(
                    "IPT uses a generated part name. Source name omitted: {}",
                    part.item.name
                )),
        );
        transfers.push(Transfer::imported(
            occurrence,
            "placement",
            Outcome::Translated,
            "world_coordinates",
        ));
        transfers.extend(part.colors.loss(occurrence));
        if part.shape.triangle_colors().iter().any(Option::is_some) {
            transfers.push(Transfer::imported(
                occurrence,
                "color",
                Outcome::Unsupported,
                "ipt_color_omitted",
            ));
        }
        Ok(Self {
            body,
            world,
            occurrence,
        })
    }
}
