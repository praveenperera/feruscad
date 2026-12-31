//! The planes above the ground that the format library puts below sketches
//!
//! The library writes the distance of such a plane as a plain number. It has to follow the sizes instead

use eyre::{OptionExt, Result, WrapErr, ensure};

use super::bytes::Reader;
use super::item;
use super::parameter::Parameter;
use super::segment::{Record, Segment};

/// The type of the item of a plane
pub const PLANE: &str = "D869265F-F339-4751-A066-91D30F81FF08";

/// Where the item says that it is beside another plane, and the owner of a further distance
const FORM: usize = 11;
const FURTHER: usize = 15;
/// Where the list of its inputs starts, with the owner of the distance as the first one
const INPUTS: usize = 129;

/// The type of a drawn plane, of the origin or of a step
const DRAWN: &str = "8D424E29-DE23-4B1F-A3AD-84C52A497D1A";

/// Where a drawn plane states its own name, which the planes of the origin leave empty
const NAME: usize = 175;

/// Whether a record is the drawn plane of a step and not one of the origin
pub fn is_of_step(segment: &Segment, record: &Record) -> bool {
    segment.type_of(record).guid == DRAWN
        && Reader::at(&record.body, NAME)
            .u32()
            .is_ok_and(|length| length > 0)
}

/// Fails when the drawn plane of a step has another form than the format library writes
pub fn check_steps(segment: &Segment) -> Result<()> {
    let drawn = segment.records().iter();
    for record in drawn.filter(|record| is_of_step(segment, record)) {
        check_step(record).wrap_err_with(|| format!("the drawn plane {}", record.id))?;
    }
    Ok(())
}

fn check_step(record: &Record) -> Result<()> {
    let mut r = Reader::at(&record.body, NAME);
    let name = r.utf16()?;
    ensure!(
        name == format!("0_{}", record.id),
        "the name is {name} and not its number"
    );
    let set = r.reference()?.ok_or_eyre("it is in no set of planes")?;
    ensure!(r.u32()? != u32::MAX, "it has no number in its set");
    ensure!(r.take(5)? == [0; 5], "it has a text");
    r.reference()?.ok_or_eyre("no step made it")?;
    ensure!(r.take(2)? == [0, 1], "it has other marks");
    ensure!(r.take(21)? == [0; 21], "it states a look");
    let [one, other] = [r.take(4)?, r.take(4)?];
    ensure!(
        [one, other] == [1.0_f32.to_le_bytes(); 2],
        "it has another scale"
    );
    ensure!(r.take(5)? == [0; 5], "it goes on after its scale");
    ensure!(r.reference()? == Some(set), "it is in two sets of planes");
    ensure!(r.left() == 0, "{} bytes follow its set", r.left());
    Ok(())
}

/// The owners of the distance of a plane and of a further one, which is 0
pub fn distances(scope: &Record) -> Result<[u64; 2]> {
    ensure!(
        Reader::at(&scope.body, FORM).u32()? == 0,
        "the plane is not beside another one"
    );
    let owner = |r: &mut Reader<'_>| r.reference()?.ok_or_eyre("a plane has no distance");
    let further = owner(&mut Reader::at(&scope.body, FURTHER))?;
    let mut inputs = Reader::at(&scope.body, INPUTS);
    ensure!(inputs.u32()? == 4, "a plane has other inputs");
    let along = owner(&mut inputs)?;
    inputs.take(2 * 11)?;
    ensure!(
        owner(&mut inputs)? == further,
        "a plane names two further distances"
    );
    Ok([along, further])
}

/// The size of an owner
pub fn size_of(segment: &Segment, owner: u64) -> Result<u64> {
    let owner = segment.get(owner)?;
    ensure!(
        segment.type_of(owner).guid == item::OWNER.guid(),
        "record {} owns no size",
        owner.id
    );
    let size = Reader::at(&owner.body, item::OWNED_SIZE).reference()?;
    size.ok_or_eyre("the owner has no size")
}

/// Sets how the distances of all planes are computed, in the order of the planes
pub fn set_distances(segment: &mut Segment, equations: &[String]) -> Result<()> {
    let mut planes: Vec<_> = segment.all_of(PLANE).into_iter().collect();
    planes.sort_by_key(|record| record.id);
    ensure!(
        planes.len() == equations.len(),
        "the file has {} planes and not {}",
        planes.len(),
        equations.len()
    );
    let sizes = planes
        .into_iter()
        .map(|scope| size_of(segment, distances(scope)?[0]))
        .collect::<Result<Vec<_>>>()?;
    for (size, equation) in sizes.into_iter().zip(equations) {
        let mut parameter = Parameter::read(segment, size)?;
        parameter.equation.clone_from(equation);
        segment.get_mut(size)?.body = parameter.encode()?;
    }
    Ok(())
}
