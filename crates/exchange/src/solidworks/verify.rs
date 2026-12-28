//! Reopen the compound document and read the actual embedded transmission

use cfb::{CompoundFile, Version};
use eyre::{OptionExt, Result, ensure};
use feruscad_files::parasolid::{ParasolidBody, read_parasolid};
use feruscad_kernel::{Face, Solid, Surface};
use flate2::read::ZlibDecoder;
use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use super::{
    Construction,
    author::{Stream, Tree},
    feature::Maker,
    graph::{Owner, Reach, Shape, Solved},
    kernel::{Names, SECTION},
    solid,
};

fn word(data: &[u8]) -> Result<usize> {
    Ok(u32::from_le_bytes(
        data.get(..4)
            .ok_or_eyre("missing frame length")?
            .try_into()?,
    ) as usize)
}

fn section(input: &mut &[u8], kind: &str) -> Result<Vec<u8>> {
    let len = word(input)?;
    let (frame, rest) = input[4..]
        .split_at_checked(len)
        .ok_or_eyre("short section")?;
    *input = rest;
    let frame = frame
        .strip_prefix(&SECTION)
        .and_then(|s| s.strip_suffix(&[0; 8]))
        .ok_or_eyre("bad frame markers")?;
    let size = word(frame)?;
    ensure!(
        word(&frame[4..])? == frame.len() - 8,
        "bad compressed length"
    );
    let mut bytes = Vec::with_capacity(size);
    ZlibDecoder::new(&frame[8..]).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() == size
            && bytes.starts_with(&super::kernel::header(kind))
            && bytes.ends_with(&[0, 1, 0, 1]),
        "invalid {kind} transmission"
    );
    Ok(bytes)
}

fn contains(bytes: &[u8], needle: &[u8]) -> bool {
    bytes.windows(needle.len()).any(|w| w == needle)
}

fn text(bytes: &[u8], s: &str) -> bool {
    let mut expected = vec![255, 254, 255, s.len() as u8];
    expected.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
    contains(bytes, &expected)
}

fn records(partition: &[u8], history: Option<&Solved>) -> Result<Vec<u8>> {
    let mut input = partition;
    let current = section(&mut input, "partition")?;
    let deltas = section(&mut input, "deltas")?;
    ensure!(input.is_empty(), "unexpected section");
    let description = b": TRANSMIT FILE created by modeller version 1300000";
    let mut xb = b"PS\0\0".to_vec();
    xb.extend((description.len() as u16).to_be_bytes());
    xb.extend(description);
    let header = super::kernel::header("partition").len();
    xb.extend(&current[header - 25..header]);
    let data = &current[header..];
    let count = history.map_or(0, |s| s.part().steps().len()) as u32;
    let rollback = &deltas[super::kernel::header("deltas").len()..];
    ensure!(rollback.starts_with(&[0, 3]), "missing rollback partition");
    let mut at = 2;
    for _ in 0..2 {
        at += if rollback[at] & 128 == 0 { 2 } else { 4 };
    }
    ensure!(
        rollback[at..at + 4] == count.to_be_bytes(),
        "wrong rollback mark"
    );
    if history.is_some() {
        // the standalone reader expects a list of roots instead of a partition world
        // keep the body pointer, record numbers and every boundary record unchanged
        ensure!(
            data.starts_with(&[0, 101, 0, 2])
                && data[21..25] == count.to_be_bytes()
                && data[25..29] == count.to_be_bytes(),
            "wrong world marks"
        );
        xb.extend([0, 74, 0, 0, 0, 1, 0, 2, 0, 0, 0, 1, 0, 1]);
        xb.extend(&data[8..10]);
        xb.extend(&data[29..]);
    } else {
        xb.extend(data)
    }
    Ok(xb)
}

pub(super) fn document(
    bytes: &[u8],
    streams: &[Stream],
    source: &Solid,
    construction: Construction<'_>,
) -> Result<()> {
    let history = match construction {
        Construction::History(solved) => Some(solved),
        Construction::Fixed { .. } => None,
    };
    let mut file = CompoundFile::open_strict(Cursor::new(bytes))?;
    ensure!(
        file.version() == Version::V3
            && file.walk().filter(|e| e.is_stream()).count() == streams.len(),
        "unexpected compound layout"
    );
    let mut read = |path: &str| -> Result<Vec<u8>> {
        let mut bytes = vec![];
        file.open_stream(path)?.read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    for (path, want) in streams {
        ensure!(read(path)? == *want, "changed stream {path}");
    }
    if let Some(solved) = history {
        let config = read("Contents/Config-0")?;
        let tree = read("Contents/Config-0-ResolvedFeatures")?;
        for (name, rhs) in solved.equations() {
            ensure!(
                text(&config, &format!("\"{name}\" = {}", rhs.text())),
                "missing equation for {name}"
            );
        }
        dimensions(solved, &tree, &config)?;
        edge_names(solved, &tree)?;
        pocket_walls(solved, &tree)?;
        for owner in solved.part().owners() {
            ensure!(text(&tree, &owner.name()), "missing {}", owner.name());
        }
    }
    let xb = records(&read("Contents/Config-0-Partition")?, history)?;
    if let Construction::Fixed { xb: original, .. } = construction {
        ensure!(original.ends_with(&xb), "changed neutral Parasolid records");
    }
    let model = read_parasolid(&xb)?;
    ensure!(
        model.bodies.len() == 1
            && model.occurrences.len() == 1
            && model.report.missing.is_empty()
            && model.report.missing_occurrences.is_empty(),
        "expected one complete solid: {:?}",
        model.report
    );
    let got = &model.bodies[0].solid;
    if let Some(solved) = history {
        face_names(&xb, &model.bodies[0], solved)?;
        compare_faces(source, got)?;
    }
    let (a, b) = (got.bounds(), source.bounds());
    // for fixed bodies the original XB records must match exactly above. Independently
    // tessellated curved surfaces can differ by the two standard chord allowances
    let curved = source
        .topology()?
        .faces()
        .iter()
        .any(|f| !matches!(f.surface(), Surface::Flat { .. }));
    let allowance = match (history, curved) {
        (_, false) => source.volume() * 1e-8,
        (Some(_), true) => volume_allowance(source)? + volume_allowance(got)?,
        (None, true) => source.volume() * 0.005,
    };
    let delta = if history.is_none() && curved {
        0.04
    } else {
        1e-5
    };
    ensure!(
        (a.low - b.low).len() < delta && (a.high - b.high).len() < delta,
        "partition bounds differ: {a:?} vs {b:?}"
    );
    let volume = source.volume();
    // the kernel measures chordal approximations of the same analytic surfaces
    ensure!(
        got.euler() == source.euler() && (got.volume() - volume).abs() <= allowance,
        "partition volume {} vs {volume} or topology differs",
        got.volume()
    );
    Ok(())
}

// the kernel keeps the chord of Tolerance::STANDARD private. Imported faces can lack a chord bound
const STANDARD_CHORD_MM: f64 = 0.01;

/// Volume between cylindrical walls and their facets, plus roundoff on the rest of the solid
pub(super) fn volume_allowance(mesh: &Solid) -> Result<f64> {
    let topology = mesh.topology()?;
    let walls = topology
        .faces()
        .iter()
        .filter(|f| matches!(f.surface(), Surface::Cylinder { .. }));
    let chordal: f64 = walls
        .map(|f| {
            let chord = mesh.chord_bound(f.number()).unwrap_or(STANDARD_CHORD_MM);
            f.area() * chord.min(STANDARD_CHORD_MM)
        })
        .sum();
    Ok(mesh.volume() * 1e-8 + chordal)
}

/// Link each face in shell order to its attribute and then to its integer name
fn face_names(xb: &[u8], body: &ParasolidBody, solved: &Solved) -> Result<()> {
    let tree = Tree { solved };
    let expected = solid::after(solved, solved.part().steps().len()).ok_or_eyre("missing body")?;
    ensure!(
        expected.faces.len() == body.faces.len() && contains(xb, b"FACE_ID_2001"),
        "wrong face inventory"
    );
    // all records in a supported feature history use two-byte pointers
    let mut attributes = BTreeMap::new();
    for record in xb
        .windows(32)
        .filter(|r| r.starts_with(&[0, 81, 0, 0, 0, 4]))
    {
        let owner = u16::from_be_bytes([record[14], record[15]]);
        let value = [record[28], record[29]];
        attributes.insert(owner, value);
    }
    for (face, (number, _)) in expected.faces.iter().zip(&body.faces) {
        let pointer = u16::try_from(number + 1)?;
        let value = attributes
            .get(&pointer)
            .ok_or_eyre("unnamed partition face")?;
        let name = tree.face(face.id);
        let mut record = vec![0, 82];
        record.extend((name.len() as u32).to_be_bytes());
        record.extend(value);
        record.extend(name.into_iter().flat_map(u32::to_be_bytes));
        ensure!(
            contains(xb, &record),
            "incorrect persistent face name for {:?}",
            face.id
        );
    }
    Ok(())
}

/// Match the solved axes, radii and limits independently of the volume check
fn compare_faces(source: &Solid, got: &Solid) -> Result<()> {
    let before = source.topology()?;
    let after = got.topology()?;
    let mut remaining: Vec<_> = after.faces().iter().collect();
    for face in before.faces().iter() {
        let i = remaining
            .iter()
            .position(|candidate| same_surface(face, candidate))
            .ok_or_eyre("partition changed a face or its limits")?;
        remaining.swap_remove(i);
    }
    ensure!(remaining.is_empty(), "extra faces in partition");
    Ok(())
}

fn same_surface(a: &Face, b: &Face) -> bool {
    const EPS: f64 = 1e-5;
    let (p, q) = (a.bounds(), b.bounds());
    if !b.is_exact() || (p.low.z - q.low.z).abs() > EPS || (p.high.z - q.high.z).abs() > EPS {
        return false;
    }
    match (a.surface(), b.surface()) {
        (
            Surface::Flat {
                through: x,
                outward: n,
            },
            Surface::Flat {
                through: y,
                outward: m,
            },
        ) => {
            (n.vector() - m.vector()).len() < EPS
                && (x - y).dot(n.vector()).abs() < EPS
                // a circular floor has chordal XY bounds. Its wall gives the axis and radius
                && (n.vector().z.abs() > 1.-EPS || ((p.low-q.low).len()<EPS && (p.high-q.high).len()<EPS))
        }
        (
            Surface::Cylinder {
                axis: x,
                radius: r,
                hollow: h,
            },
            Surface::Cylinder {
                axis: y,
                radius: s,
                hollow: k,
            },
        ) => {
            h == k
                && (r - s).abs() < EPS
                && (x.through.x - y.through.x).abs() < EPS
                && (x.through.y - y.through.y).abs() < EPS
                && x.direction.vector().z.abs() > 1. - EPS
                && y.direction.vector().z.abs() > 1. - EPS
        }
        _ => false,
    }
}

fn dimensions(solved: &Solved, features: &[u8], config: &[u8]) -> Result<()> {
    let part = solved.part();
    let sizes = part.sizes();
    let counts = part.counts();
    for (index, size) in part.dimensions().into_iter().enumerate() {
        let mut parameter = if let Some((_, length)) = sizes.iter().find(|(id, _)| *id == size) {
            length.metres().to_le_bytes().to_vec()
        } else {
            let (_, count) = counts
                .iter()
                .find(|(id, _)| *id == size)
                .ok_or_eyre("unknown dimension")?;
            count.get().to_le_bytes().to_vec()
        };
        parameter.extend([0; 3]);
        parameter.extend((super::author::FIRST_SIZE + index as u32).to_le_bytes());
        ensure!(
            contains(features, &parameter) || contains(config, &parameter),
            "incorrect stored value for {size}"
        );
    }
    Ok(())
}

fn selections(features: &[u8], count: u32, kind: u32) -> impl Iterator<Item = &[u8]> + Clone {
    let selector = [1_u32, 0, count, kind << 8, 0]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    features
        .windows(selector.len())
        .enumerate()
        .filter(move |(_, w)| *w == selector)
        .filter_map(|(i, _)| features.get(i + 38..))
}

/// Check the two side names and both end names of each selected vertical edge
fn edge_names(solved: &Solved, features: &[u8]) -> Result<()> {
    let part = solved.part();
    let fillets = part.round.iter().flat_map(|r| &r.corners);
    let bevels = part.bevel.iter().flat_map(|b| &b.corners);
    let base = Tree { solved }.base();
    let edges = selections(features, 4, 2);
    for &corner in fillets.chain(bevels) {
        let sides = [corner as u32 + 1, (corner as u32 + 1) % 4 + 1];
        let names = [&sides[..1], &sides[1..], &[0, 0], &[1, 0]];
        ensure!(
            edges
                .clone()
                .any(|input| selected_faces(input, names.map(|name| (base, name))).is_some()),
            "missing edge name at corner {corner}"
        );
    }
    Ok(())
}

/// Follow the four neighbours counter-clockwise around the first wall of each rectangular cut
fn pocket_walls(solved: &Solved, features: &[u8]) -> Result<()> {
    let part = solved.part();
    let tree = Tree { solved };
    let base = tree.base();
    let rings = selections(features, 6, 3);
    for (index, cut) in part.cuts.iter().enumerate() {
        if matches!(cut.shape, Shape::Circle { .. }) {
            continue;
        }
        let maker = tree.maker(Owner::Cut(index));
        let upper = matches!(cut.reach, Reach::FromTop(_) | Reach::ThroughFromTop);
        let top = (base, &[1, 0][..]);
        let bottom = (base, &[0, 0][..]);
        let floor = (maker, &[1, 0, 0][..]);
        let blind = matches!(cut.reach, Reach::Blind(d) | Reach::FromTop(d) if d != part.thickness);
        let first = (maker, &[1, u32::MAX, 0][..]);
        let left = (maker, &[2, u32::MAX, 0][..]);
        let right = (maker, &[4, u32::MAX, 0][..]);
        let names = if upper {
            [first, top, left, if blind { floor } else { bottom }, right]
        } else {
            [first, bottom, right, if blind { floor } else { top }, left]
        };
        ensure!(
            rings
                .clone()
                .any(|input| selected_faces(input, names).is_some()),
            "wrong wall neighbours for {}",
            Owner::Cut(index).name()
        );
    }
    Ok(())
}

fn selected_faces<const N: usize>(mut input: &[u8], names: [(Maker, &[u32]); N]) -> Option<()> {
    for (base, own) in names {
        // first use of a surface class includes its schema and name
        let class = if input.starts_with(&[255; 2]) {
            let [_, _, _, _, lo, hi] = input.first_chunk::<6>()?;
            6 + usize::from(u16::from_le_bytes([*lo, *hi]))
        } else {
            2
        };
        // the null pointer, feature class and document reference precede the maker
        input = input.get(class + 6..)?;
        for n in [base.id, base.stamp.unix()].iter().chain(own) {
            input = input.strip_prefix(&n.to_le_bytes())?;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::{STANDARD_CHORD_MM, compare_faces, volume_allowance};
    use feruscad_kernel::{BoxPosition, ORIGIN, RoundOptions, Tolerance, block, cylinder, v3};

    #[test]
    fn chord_allowance_cannot_hide_a_changed_hole() {
        assert_eq!(
            Tolerance::new(STANDARD_CHORD_MM, 8.).unwrap(),
            Tolerance::STANDARD
        );
        let stock = block(v3(10., 10., 10.), BoxPosition::Corner(ORIGIN)).unwrap();
        let drill = |x, radius, depth| {
            let tool = cylinder(
                radius,
                depth,
                RoundOptions {
                    at: v3(x, 5., 0.),
                    ..Default::default()
                },
            )
            .unwrap();
            stock.cut(&tool).unwrap()
        };
        let source = drill(5., 3., 6.);
        let allowance = volume_allowance(&source).unwrap();
        assert!(allowance > 0.);
        compare_faces(&source, &source).unwrap();
        for other in [
            drill(5.001, 3., 6.),
            drill(5., 3.001, 6.),
            drill(5., 3., 6.001),
        ] {
            assert!((source.volume() - other.volume()).abs() < allowance);
            assert!(compare_faces(&source, &other).is_err());
        }
    }
}
