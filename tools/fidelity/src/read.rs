use std::{
    collections::BTreeMap,
    io::{Cursor, Read},
    str,
};

use color_eyre::{
    Result,
    eyre::{ensure, eyre},
};
use feruscad_files::{FcstdForm, FileUnit, read_glb, read_obj, read_step, read_stl, read_threemf};
use feruscad_kernel::{Bounds, Color, ORIGIN, Painted, Tolerance, V3, v3};
use roxmltree::Document;
use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::{
    cases::Case,
    export::{Export, Format},
};

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Readback {
    Solid {
        bodies: usize,
        triangles: usize,
        volume: f64,
        mesh_error: f64,
        bounds_mm: f64,
        names: Vec<String>,
        colors: Vec<BTreeMap<String, f64>>,
        euler: Vec<i64>,
    },
    Iges {
        solids: usize,
        shells: usize,
        faces: usize,
    },
    Document {
        features: usize,
        fixed: Vec<String>,
        face_color_loss: bool,
        faces: usize,
    },
    Drawing {
        layers: Vec<String>,
        closed: usize,
        open: usize,
        length_mm: f64,
        area_mm2: f64,
    },
}

pub(crate) fn check(
    case: &Case,
    format: Format,
    file: &Export,
    converted: bool,
    issues: &mut Vec<String>,
) -> Result<Readback> {
    let data = &file.bytes;
    let mut parts = Vec::new();
    let mut names = Vec::new();
    let mm = FileUnit::Millimeter;
    match format {
        Format::Ap214 | Format::Ap242 => {
            let schema = if format == Format::Ap214 {
                "AUTOMOTIVE_DESIGN"
            } else {
                "AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF"
            };
            ensure!(str::from_utf8(data)?.contains(schema), "wrong STEP schema");
            let model = read_step(data, Tolerance::STANDARD)?;
            ensure!(
                model.bodies.iter().all(|b| b.unplaced == 0),
                "unplaced STEP occurrence"
            );
            for body in model.whole()?.bodies() {
                for copy in body.copies {
                    names.push(body.name.to_string());
                    parts.push(body.painted.moved(copy.place.map())?);
                }
            }
        }
        Format::Glb => {
            let result = read_glb(data, FileUnit::Meter)?;
            ensure!(result.skipped == 0, "skipped GLB meshes");
            for part in result.parts {
                names.push(part.name);
                parts.extend(part.mesh.to_painted()?);
            }
        }
        Format::ThreeMf => {
            let result = read_threemf(data)?;
            ensure!(result.skipped == 0, "skipped 3MF parts");
            for part in result.parts {
                names.push(part.name);
                parts.extend(part.mesh.to_painted()?);
            }
        }
        Format::Obj => {
            for part in read_obj(data, mm)? {
                names.push(part.name);
                parts.extend(part.mesh.to_solids()?.iter().map(|s| s.painted()));
            }
        }
        Format::Stl => parts.extend(read_stl(data, mm)?.to_solids()?.iter().map(|s| s.painted())),
        Format::Iges => return iges(case, file),
        Format::Fixed | Format::History => return document(case, format, file, issues),
        Format::Dxf | Format::Svg => unreachable!("drawing"),
    }
    ensure!(
        parts.len() == case.places.len(),
        "expected {} occurrences, got {}",
        case.places.len(),
        parts.len()
    );
    let mut expected = case.occurrences()?;
    // the assembly writer centers the entire group on the bed in one translation
    let shift = if format == Format::ThreeMf {
        let bed = feruscad::Printer::unmeasured().bed();
        let group = expected
            .iter()
            .fold(Bounds::NONE, |b, p| b.join(p.solid().bounds()));
        let center = group.center();
        v3(
            bed.width.in_mm() / 2. - center.x,
            bed.depth.in_mm() / 2. - center.y,
            -group.low.z,
        )
    } else {
        ORIGIN
    };
    // occurrences are separated along x, including the copies merged in STL
    for set in [&mut expected, &mut parts] {
        set.sort_by(|a, b| {
            a.solid()
                .bounds()
                .low
                .x
                .total_cmp(&b.solid().bounds().low.x)
        });
    }
    let mut wanted: Vec<_> = (0..parts.len())
        .map(|i| match format {
            Format::Obj | Format::ThreeMf => case.label(i),
            _ => case.id.into(),
        })
        .collect();
    wanted.sort();
    names.sort();
    if format != Format::Stl && names != wanted {
        issues.push("name".into());
    }
    let mut bounds_mm: f64 = 0.;
    let mut colors = Vec::new();
    let mut volume = 0.;
    let mut triangles = 0;
    let mut euler = Vec::new();
    for (source, part) in expected.iter().zip(&parts) {
        let s = part.solid();
        let original = source.solid();
        let actual = s.bounds();
        let target = original.bounds();
        for V3 { x, y, z } in [
            actual.low - target.low - shift,
            actual.high - target.high - shift,
        ] {
            bounds_mm = bounds_mm.max(x.abs()).max(y.abs()).max(z.abs());
        }
        if s.euler() != original.euler() {
            issues.push("topology".into());
        }
        euler.push(s.euler());
        volume += s.volume();
        triangles += s.triangle_count();
        let areas = painted_area(part);
        if !matches!(format, Format::Stl | Format::Obj)
            && painted_area(source)
                .iter()
                .any(|(c, a)| areas.get(c).is_none_or(|v| (v - a).abs() > 1e-4))
        {
            issues.push("color".into());
        }
        colors.push(areas);
    }
    let mesh_error = (volume / (case.shape.solid().volume() * parts.len() as f64) - 1.).abs();
    let tessellated = converted || matches!(format, Format::Ap214 | Format::Ap242);
    if mesh_error > if tessellated { 0.01 } else { 1e-5 } {
        issues.push("volume".into());
    }
    if bounds_mm > if tessellated { 0.05 } else { 1e-4 } {
        issues.push("placement".into());
    }
    if !tessellated && triangles != case.shape.solid().triangle_count() * parts.len() {
        issues.push("triangles".into());
    }
    Ok(Readback::Solid {
        bodies: parts.len(),
        triangles,
        volume,
        mesh_error,
        bounds_mm,
        names,
        colors,
        euler,
    })
}

fn painted_area(shape: &Painted) -> BTreeMap<String, f64> {
    let mut areas = BTreeMap::new();
    for (triangle, color) in shape.triangle_colors().numbered() {
        if let Some(c) = color {
            let [a, b, d] = shape.solid().triangle(triangle);
            *areas.entry(c.to_string()).or_default() += 0.5 * (b - a).cross(d - a).len();
        }
    }
    areas
}

fn iges(case: &Case, file: &Export) -> Result<Readback> {
    let text = str::from_utf8(&file.bytes)?;
    ensure!(text.is_ascii(), "non-ASCII IGES");
    let mut sections = [0_usize; 5];
    let mut current = 0;
    let mut directory = Vec::new();
    let mut params = Vec::new();
    let mut end = "";
    for line in text.lines() {
        ensure!(line.len() == 80, "bad IGES record");
        let section = b"SGDPT"
            .iter()
            .position(|&c| c == line.as_bytes()[72])
            .ok_or_else(|| eyre!("bad section"))?;
        ensure!(section >= current, "out of order section");
        current = section;
        sections[section] += 1;
        ensure!(
            line[73..].trim().parse::<usize>()? == sections[section],
            "bad sequence"
        );
        match section {
            2 => directory.push(line),
            3 => params.push(line),
            4 => end = line[..72].trim_end(),
            _ => {}
        }
    }
    let [s, g, d, p, t] = sections;
    ensure!(
        s * g > 0 && d.is_multiple_of(2) && t == 1 && end == format!("S{s:7}G{g:7}D{d:7}P{p:7}"),
        "bad IGES totals"
    );
    let mut entities = BTreeMap::new();
    let mut face_colors = BTreeMap::<usize, usize>::new();
    let mut palette = BTreeMap::new();
    let mut next = 0;
    for (i, pair) in directory.as_chunks::<2>().0.iter().enumerate() {
        let kind = pair[0][..8].trim().parse::<usize>()?;
        ensure!(
            pair[0][..8] == pair[1][..8] && pair[0][8..16].trim().parse::<usize>()? == next + 1,
            "bad directory entry"
        );
        let count = pair[1][24..32].trim().parse::<usize>()?;
        if kind == 510
            && let Some(id) = pair[1][16..24].trim().strip_prefix('-')
        {
            *face_colors.entry(id.parse()?).or_default() += 1;
        }
        let mut data = String::new();
        for line in params
            .get(next..)
            .and_then(|v| v.get(..count))
            .ok_or_else(|| eyre!("missing parameters"))?
        {
            ensure!(
                line[64..72].trim().parse::<usize>()? == i * 2 + 1,
                "bad IGES back pointer"
            );
            data.push_str(line[..64].trim_end());
        }
        next += count;
        ensure!(
            data.starts_with(&format!("{kind},")) && data.ends_with(';'),
            "bad IGES parameters"
        );
        if kind == 314 {
            palette.insert(i * 2 + 1, rgb(&data)?);
        }
        entities.entry(kind).or_insert_with(Vec::new).push(data);
    }
    let count = |kind| entities.get(&kind).map_or(0, Vec::len);
    let (solids, shells, faces) = (count(186), count(514), count(510));
    ensure!(
        next == p
            && solids == case.places.len()
            && shells >= solids
            && Some(faces) == file.faces
            && faces > 0,
        "missing IGES topology"
    );
    for i in 0..solids {
        let name = case.label(i);
        ensure!(
            entities
                .get(&406)
                .is_some_and(|v| v.contains(&format!("406,1,{}H{name};", name.len()))),
            "missing IGES name"
        );
    }
    let mut used = BTreeMap::new();
    for (id, n) in face_colors {
        let color = palette
            .get(&id)
            .ok_or_else(|| eyre!("missing IGES color"))?;
        used.insert(*color, n);
    }
    let mut expected = BTreeMap::new();
    let mut by_face = BTreeMap::new();
    for (triangle, color) in case.shape.triangle_colors().numbered() {
        if let Some(c) = color {
            by_face.insert(case.shape.solid().face_numbers()[triangle], *c);
        }
    }
    for c in by_face.values() {
        *expected.entry(*c).or_insert(0) += solids;
    }
    ensure!(used == expected, "IGES face color mismatch");
    Ok(Readback::Iges {
        solids,
        shells,
        faces,
    })
}

fn rgb(rgb: &str) -> Result<Color> {
    let mut channels = rgb
        .split(',')
        .skip(1)
        .map(|s| s.replace('D', "E").parse::<f64>());
    let mut read = || -> Result<u8> {
        Ok((channels.next().ok_or_else(|| eyre!("short RGB"))?? * 2.55).round() as u8)
    };
    Ok(Color {
        red: read()?,
        green: read()?,
        blue: read()?,
    })
}

fn document(
    case: &Case,
    format: Format,
    file: &Export,
    issues: &mut Vec<String>,
) -> Result<Readback> {
    let mut archive = ZipArchive::new(Cursor::new(&file.bytes))?;
    let mut entry = |name: &str| -> Result<String> {
        let mut text = String::new();
        archive.by_name(name)?.read_to_string(&mut text)?;
        Ok(text)
    };
    let xml = entry("Document.xml")?;
    let gui = entry("GuiDocument.xml")?;
    let doc = Document::parse(&xml)?;
    let view = Document::parse(&gui)?;
    ensure!(
        doc.root_element().has_tag_name("Document") && file.bodies.len() == case.places.len(),
        "bad FreeCAD document"
    );
    let mut features = 0;
    let mut fixed = Vec::new();
    for (i, body) in file.bodies.iter().enumerate() {
        features += body.features;
        fixed.extend(body.fixed.iter().map(ToString::to_string));
        let label = case.label(i);
        let object = doc
            .descendants()
            .filter(|n| n.has_tag_name("Object"))
            .find(|n| {
                n.descendants()
                    .any(|s| s.has_tag_name("String") && s.attribute("value") == Some(&label))
            })
            .ok_or_else(|| eyre!("missing label {label}"))?;
        if format == Format::Fixed && body.form() != FcstdForm::Fixed {
            issues.push("fixed form".into());
        }
        if format == Format::History
            && case.history.is_described()
            && body.form() != FcstdForm::Parametric
        {
            issues.push("history".into());
        }
        if case.places.len() > 1 {
            let pos = object
                .descendants()
                .find(|n| n.has_tag_name("PropertyPlacement"))
                .ok_or_else(|| eyre!("missing placement"))?;
            let value = |attr| -> Result<f64> {
                Ok(pos
                    .attribute(attr)
                    .ok_or_else(|| eyre!("missing {attr}"))?
                    .parse()?)
            };
            let map = case.places[i].map();
            let (z, w) = (value("Q2")?, value("Q3")?);
            for (attribute, wanted) in [
                ("Px", map.origin.x),
                ("Py", map.origin.y),
                ("Pz", map.origin.z),
                ("Q0", 0.),
                ("Q1", 0.),
            ] {
                ensure!((value(attribute)? - wanted).abs() < 1e-8, "wrong placement");
            }
            ensure!(
                (2. * z * w - map.x.y).abs() < 1e-8 && (1. - 2. * z * z - map.x.x).abs() < 1e-8,
                "wrong rotation"
            );
        }
    }
    let face_color_loss = file.bodies.iter().all(|b| b.lost_colors);
    if let Some(c) = case.shape.color() {
        let packed = u32::from_be_bytes([c.red, c.green, c.blue, 0]).to_string();
        ensure!(
            view.descendants()
                .any(|n| n.has_tag_name("PropertyColor") && n.attribute("value") == Some(&packed)),
            "missing body color"
        );
        if !face_color_loss {
            issues.push("silent:color".into());
        }
    }
    let mut faces = 0;
    let mut shapes = 0;
    for name in doc
        .descendants()
        .filter_map(|n| n.attribute("file"))
        .filter(|s| s.ends_with(".brp"))
    {
        let brep = entry(name)?;
        ensure!(
            brep.starts_with("CASCADE Topology")
                && brep.contains("\nSo\n")
                && brep.contains("\nSh\n"),
            "invalid embedded solid"
        );
        faces += brep.lines().filter(|&l| l == "Fa").count();
        shapes += 1;
    }
    ensure!(
        shapes == fixed.len() && (shapes == 0 || faces > 0),
        "missing embedded faces"
    );
    let declared = doc
        .descendants()
        .filter(|n| {
            n.has_tag_name("Object")
                && n.attribute("type")
                    .is_some_and(|s| s.starts_with("Part::") && s != "Part::Feature")
        })
        .count();
    ensure!(
        declared == features,
        "expected {features} features, read {declared}"
    );
    Ok(Readback::Document {
        features,
        fixed,
        face_color_loss,
        faces,
    })
}
