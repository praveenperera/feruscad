//! Changes one record of a good archive at a time, which the check has to notice

use eyre::{OptionExt, Result, ensure};
use feruscad_files::parametric::{
    FirstFeature, FirstWork, Formula, HistoryMode, Key, ModelParts, Parameters, ParametricModel,
    PlannedLoop, PlannedPart, PlannedPlane, PlannedPoint, PlannedRule, PlannedSketch,
    PlannedTransform, StepOrigin,
};
use feruscad_kernel::v2;

use super::super::structure::assembly::stored::{JOINT, Stored, timeline_record};
use super::super::structure::bytes::Writer;
use super::super::structure::package::Package;
use super::super::structure::parameter::{self, Parameter};
use super::super::structure::segment::Segment;
use super::super::structure::tables::{Table, Timeline};
use super::{FusionAssembly, write_fusion_assembly};

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

/// A disc on the ground and another one that floats above it and is turned
fn discs() -> Result<FusionAssembly> {
    let disc = |name: &str, place| {
        let sketch = PlannedSketch::new(
            vec![PlannedPoint {
                name: key("m"),
                near: v2(0.0, 0.0),
            }],
            vec![PlannedRule::At {
                point: key("m"),
                x: Formula::mm(0.0),
                y: Formula::mm(0.0),
            }],
            PlannedLoop::Circle {
                center: key("m"),
                radius: Formula::of(&key("wide")) / 2.0,
            },
            vec![],
        );
        let first = FirstFeature {
            name: key("disc"),
            work: FirstWork::Pad {
                on: PlannedPlane::xy(),
                sketch: sketch?,
                height: Formula::mm(if name == "low" { 4.0 } else { 6.0 }),
                origin: StepOrigin::Authored,
            },
        };
        let mut own = PlannedPart::single(key(name), first, vec![]);
        own.place = place;
        Ok::<_, eyre::Report>(own)
    };
    let up =
        PlannedTransform::Translate([Formula::mm(0.0), Formula::mm(0.0), Formula::of(&key("gap"))]);
    let sizes = vec![
        (key("wide"), Formula::mm(30.0)),
        (key("gap"), Formula::mm(17.0)),
    ];
    let own = ModelParts {
        parameters: Parameters::new(sizes)?,
        parts: vec![disc("low", None)?, disc("high", Some(up))?],
        ..Default::default()
    };
    let model = ParametricModel::new(key("discs"), own)?;
    Ok(write_fusion_assembly(
        &model.rebuild()?,
        HistoryMode::Strict,
    )?)
}

/// Says why the check refuses the archive after a change of its design
fn refusal(of: &FusionAssembly, change: impl FnOnce(&mut Segment) -> Result<()>) -> Result<String> {
    let mut package = Package::read(&of.export.bytes)?;
    let (path, mut design) = Segment::of(&package, "Design")?;
    change(&mut design)?;
    design.put(&mut package, &path)?;
    let refused = of.check(&package.write()?);
    let error = refused.err().ok_or_eyre("the damaged archive passes")?;
    Ok(error.to_string())
}

fn assert_noticed(
    of: &FusionAssembly,
    why: &str,
    change: impl FnOnce(&mut Segment) -> Result<()>,
) -> Result<()> {
    let found = refusal(of, change)?;
    ensure!(found.contains(why), "{found} and not {why}");
    Ok(())
}

/// Puts another number over the last one of its kind in a record
fn swap(design: &mut Segment, id: u64, old: f64, new: f64) -> Result<()> {
    let body = &mut design.get_mut(id)?.body;
    let mut places = body.windows(8).enumerate().rev();
    let at = places.find(|(_, own)| *own == old.to_le_bytes());
    let at = at.ok_or_eyre("the record has no such number")?.0;
    body[at..at + 8].copy_from_slice(&new.to_le_bytes());
    Ok(())
}

/// The record of the size with an equation that belongs to a step or to nothing
fn size(design: &Segment, is_owned: bool, equation: &str) -> Result<(u64, Parameter)> {
    let mut all = parameter::all(design)?.into_iter();
    let found = all.find(|(_, own)| own.owner.is_some() == is_owned && own.equation == equation);
    found.ok_or_eyre("no such size")
}

#[test]
fn each_fault_is_noticed() -> Result<()> {
    let of = discs()?;
    let high = of.occurrences[1].record;
    ensure!(
        refusal(&of, |_| Ok(())).is_err(),
        "an untouched archive fails"
    );

    assert_noticed(&of, "elsewhere after its last step", |design| {
        swap(design, high, 1.7, 1.9)
    })?;
    let low = of.occurrences[0].record;
    assert_noticed(&of, "low is not on the ground", |design| {
        // the flag stands after the reference of the component and its two numbers
        let flag = &mut design.get_mut(low)?.body[8 + 5 + 11 + 9];
        ensure!(*flag == 1, "the lower disc is not on the ground");
        *flag = 0;
        Ok(())
    })?;
    assert_noticed(&of, "high is held", |design| {
        let joint = design.all_of(JOINT).first().ok_or_eyre("no joint")?.id;
        let body = &design.get(joint)?.body;
        // the flag after the reference of a side says that its frame is the origin
        let at = 22 + 11 + 6;
        ensure!(body[at] == 1, "the frame of the disc is not its origin");
        let mut frame = Writer::default();
        for value in [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]
        .concat()
        {
            frame.f64(value);
        }
        let mut body = body.clone();
        body.splice(at..=at, [vec![0], frame.0].concat());
        design.get_mut(joint)?.replace(body)
    })?;

    assert_noticed(&of, "its equation 17 mm gives", |design| {
        let (id, _) = size(design, false, "17 mm")?;
        swap(design, id, 1.7, 1.9)
    })?;
    assert_noticed(&of, "gap is computed as", |design| {
        let (id, mut own) = size(design, false, "17 mm")?;
        own.equation = "34 mm / 2".into();
        design.get_mut(id)?.body = own.encode()?;
        Ok(())
    })?;
    assert_noticed(&of, "high is held at", |design| {
        let (id, mut own) = size(design, true, "gap")?;
        own.equation = "17 mm".into();
        design.get_mut(id)?.body = own.encode()?;
        Ok(())
    })?;
    assert_noticed(&of, "the sizes have the families", |design| {
        let (id, mut own) = size(design, true, "gap")?;
        own.family += 1;
        design.get_mut(id)?.body = own.encode()?;
        Ok(())
    })?;
    assert_noticed(&of, "the timeline is", |design| {
        let id = timeline_record(design)?;
        let mut steps = Timeline::read(design.get(id)?)?;
        steps.items().reverse();
        design.get_mut(id)?.body = steps.encode()?;
        Ok(())
    })?;
    Ok(())
}

/// Without a free tag above those of the bodies, Fusion opens a component without its body
#[test]
fn a_taken_body_tag_is_noticed_in_any_component() -> Result<()> {
    let of = discs()?;
    let package = Package::read(&of.export.bytes)?;
    let paths = package.find("Breps.BlobParts", ".smbh");
    ensure!(paths.len() == 2, "{paths:?}");
    for path in paths {
        let mut bytes = package.get(path)?.to_vec();
        let mark = b"history_stream";
        let at = bytes.windows(mark.len()).position(|own| own == mark);
        // three whole numbers of nine bytes and the kind of the fourth one stand before its value
        let at = at.ok_or_eyre("no history")? + mark.len() + 3 * 9 + 1;
        bytes[at..at + 8].copy_from_slice(&0_i64.to_le_bytes());
        let mut damaged = package.clone();
        damaged.set(path, bytes)?;
        let refused = of.check(&damaged.write()?).err();
        let refused = refused
            .ok_or_eyre("the damaged archive passes")?
            .to_string();
        ensure!(
            refused.contains("gives 0 as the next free one"),
            "{refused}"
        );
    }
    Ok(())
}

#[test]
fn a_place_is_computed_from_its_joint() -> Result<()> {
    let of = discs()?;
    let package = Package::read(&of.export.bytes)?;
    let stored = Stored::read(&Segment::of(&package, "Design")?.1)?;
    let joints: Vec<_> = stored
        .occurrences
        .values()
        .map(|own| own.joint.is_some())
        .collect();
    ensure!(joints == [false, true], "{joints:?}");
    for gap in [17.0, 3.0, -8.0] {
        let found = of.edited("gap", gap)?;
        let [_, _, _, at] = found[1].place.map().columns();
        ensure!((at.z - gap).abs() < 1e-9, "{at:?} for {gap}");
    }
    Ok(())
}
