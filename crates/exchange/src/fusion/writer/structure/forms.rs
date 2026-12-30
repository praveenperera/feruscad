//! The forms of the records in a stream of solids that Fusion opens
//!
//! The format library writes some records in a shorter form, which Fusion calls corrupt. Each such
//! form is named here with the one that replaces it. A record in any other form is an error, because
//! nothing shows that Fusion would open it

use eyre::{Result, bail, ensure};

use super::super::unsupported;
use super::kernel::{Entity, Revision, Token, name, values};

/// The families of the attributes that the writer and the format library hang on entities
const FAMILIES: [&[u8]; 2] = [b"generic_tag_attrib_def", b"sketch_attrib_def"];

/// The records whose values all have one form, with a letter for each value as in [`letter`]
const FORMS: [(&str, &str); 20] = [
    ("asmheader", "rit"),
    ("body", "rirrrr"),
    ("lump", "rirrrr"),
    ("shell", "rirrrrrr"),
    ("face", "rirrrrrrbb"),
    ("loop", "rirrrr"),
    ("coedge", "rirrrrrbrir"),
    ("edge", "rirrfrfrrbt"),
    ("vertex", "rirrir"),
    ("point", "rirp"),
    ("plane-surface", "rirpwwbbbbb"),
    ("cone-surface", "rirpwwfbbfffbbbbb"),
    ("sphere-surface", "rirpfwwbbbbb"),
    ("torus-surface", "rirpwffwbbbbb"),
    ("straight-curve", "rirpwbb"),
    ("ellipse-curve", "rirpwwfbb"),
    ("string_attrib-name_attrib-gen-attrib", "rirrriiiitt"),
    ("Begin-of-ASM-History-Data-history_stream", "iiiirrrr"),
    ("End-of-ASM-data", ""),
    ("delta_state", STATE),
];

/// A state that changes nothing
const STATE: &str = "iiirrrrrbii";

/// Faces and curves that the format library leaves without the marks for their ranges, with how many
/// marks are missing. A mark of no says that the range has no end
const OPEN_ENDED: [(&str, &str, usize); 6] = [
    ("plane-surface", "rirpwwb", 4),
    ("cone-surface", "rirpwwfbbfffb", 4),
    ("sphere-surface", "rirpfwwb", 4),
    ("torus-surface", "rirpwffwb", 4),
    ("straight-curve", "rirpw", 2),
    ("ellipse-curve", "rirpwwf", 2),
];

/// How far the squares of a sine and a cosine may be from 1 together
const TURN: f64 = 1e-9;

fn letter(token: &Token) -> char {
    match token {
        Token::Int(_) => 'i',
        Token::Real(_) => 'f',
        Token::Text(..) => 't',
        Token::Is(_) => 'b',
        Token::Ref(_) => 'r',
        Token::Name(_) | Token::Base(_) => 'n',
        Token::Open => '{',
        Token::Close => '}',
        Token::Place(_) => 'p',
        Token::Way(_) => 'w',
        Token::Choice(_) => 'c',
        Token::Flat(_) => 'u',
        Token::Other(..) => '?',
    }
}

fn form_of(values: &[Token]) -> String {
    values.iter().map(letter).collect()
}

/// Brings a record of the format library into the form that Fusion opens, and leaves one alone that
/// has it already. Any other form is an error
pub fn normalize(entity: &mut Entity, revision: Revision) -> Result<()> {
    let kind = name(entity);
    let form = form_of(values(entity));
    match kind.as_str() {
        "asmheader" if form == "t" => {
            let start = entity.len() - 1;
            entity.splice(start..start, [Token::Ref(-1), Token::Int(-1)]);
        }
        // older kernels call a lump a region
        "region" => entity[0] = Token::Name("lump".to_owned()),
        "intcurve-curve" if is_bare(values(entity)) => {
            let start = entity.len() - values(entity).len();
            let poles = entity.split_off(start + 4);
            entity.extend(exact_curve(poles, revision));
        }
        _ => {
            let mut open = OPEN_ENDED.iter();
            let open = open.find(|(own, short, _)| *own == kind && *short == form);
            if let Some((_, _, marks)) = open {
                entity.extend(std::iter::repeat_n(Token::Is(false), *marks));
            }
        }
    }
    check(entity, revision)
}

/// Fails unless a record has a form that Fusion opens
pub fn check(entity: &[Token], revision: Revision) -> Result<()> {
    let kind = name(entity);
    let own = values(entity);
    ensure!(
        own.iter().all(is_finite),
        "a record {kind} has a number without an end"
    );
    match kind.as_str() {
        "intcurve-curve" => return check_curve(own, revision),
        "spline-surface" => return check_surface(own, revision),
        "pcurve" => return check_pcurve(own, revision),
        "ATTRIB_CUSTOM-attrib" => return check_attribute(own),
        _ => {}
    }
    let form = form_of(own);
    let Some((_, known)) = FORMS.iter().find(|(own, _)| *own == kind) else {
        bail!("a stream of solids has an unknown record {kind:?} with the values {form:?}");
    };
    if kind == "delta_state" && form != *known {
        return check_state(&form);
    }
    ensure!(
        form == *known,
        "a record {kind} has the values {form:?} and not {known:?}"
    );
    check_shape(&kind, &own[3.min(own.len())..])
}

fn is_finite(token: &Token) -> bool {
    match token {
        Token::Real(value) => value.is_finite(),
        Token::Place(own) | Token::Way(own) => own.iter().all(|value| value.is_finite()),
        Token::Flat(own) => own.iter().all(|value| value.is_finite()),
        _ => true,
    }
}

/// The numbers of a round face have to belong together
fn check_shape(kind: &str, own: &[Token]) -> Result<()> {
    match (kind, own) {
        (
            "cone-surface",
            [
                _,
                _,
                _,
                Token::Real(ratio),
                _,
                _,
                Token::Real(sine),
                Token::Real(cosine),
                ..,
            ],
        ) => {
            let turn = sine.mul_add(*sine, cosine * cosine);
            ensure!(
                (turn - 1.0).abs() < TURN && *ratio > 0.0,
                "a cone leans by the sine {sine} and the cosine {cosine} with the ratio {ratio}"
            );
        }
        ("sphere-surface", [_, Token::Real(radius), ..]) => {
            ensure!(*radius != 0.0, "a ball has no radius");
        }
        ("torus-surface", [_, _, Token::Real(_), Token::Real(radius), ..]) => {
            ensure!(*radius != 0.0, "a ring has no thickness");
        }
        _ => {}
    }
    Ok(())
}

/// A state lists what it changed: a mark and the two numbers of each entity
fn check_state(form: &str) -> Result<()> {
    let rows = form
        .strip_prefix("iiirrrrrbiri")
        .and_then(|rest| rest.strip_suffix("iii"));
    ensure!(
        rows.is_some_and(|rows| rows.len() % 3 == 0 && rows.replace("irr", "").is_empty()),
        "a state of the history has the values {form:?}"
    );
    Ok(())
}

fn check_attribute(own: &[Token]) -> Result<()> {
    let form = form_of(own);
    let rest = form.strip_prefix("rirrrt");
    ensure!(
        rest.is_some_and(|rest| rest.bytes().all(|own| b"it".contains(&own))),
        "an attribute has the values {form:?}"
    );
    let Some(Token::Text(_, family)) = own.get(5) else {
        bail!("an attribute names no family");
    };
    ensure!(
        FAMILIES.contains(&family.as_slice()),
        "an attribute has the unknown family {}",
        String::from_utf8_lossy(family)
    );
    Ok(())
}

/// The nested construction of a curve or a face, with the values before and after it
fn nested<'a>(own: &'a [Token], what: &str) -> Result<(String, &'a [Token], String)> {
    let start = own.iter().position(|value| *value == Token::Open);
    let end = own.iter().rposition(|value| *value == Token::Close);
    let Some((start, end)) = start.zip(end).filter(|(start, end)| start < end) else {
        // a spline is a nested construction in all Fusion files, and never a bare list of poles
        return Err(unsupported(format!(
            "Fusion cannot open the stored form of a free-form {what}, use STEP for this part"
        )));
    };
    Ok((
        form_of(&own[..start]),
        &own[start + 1..end],
        form_of(&own[end + 1..]),
    ))
}

/// Whether a construction is one that was stored before and is named by its number here
fn is_shared(inside: &[Token]) -> bool {
    matches!(inside, [Token::Name(kind), Token::Int(_)] if kind == "ref")
}

fn is_built(inside: &[Token], wanted: &str, revision: Revision) -> bool {
    matches!(inside, [Token::Name(kind), Token::Int(own), Token::Choice(0), Token::Name(poles), ..]
        if kind == wanted && *own == revision.number() && is_poles(poles))
}

fn is_poles(kind: &str) -> bool {
    ["nubs", "nurbs"].contains(&kind)
}

fn is_bare(own: &[Token]) -> bool {
    matches!(own, [Token::Ref(_), Token::Int(_), Token::Ref(_), Token::Is(_), Token::Name(kind), ..]
        if is_poles(kind))
}

fn check_curve(own: &[Token], revision: Revision) -> Result<()> {
    let (before, inside, after) = nested(own, "curve")?;
    ensure!(
        before == "rirb" && after == "bb" && is_built(inside, "exact_int_cur", revision),
        "a free-form curve has another construction"
    );
    Ok(())
}

fn check_surface(own: &[Token], revision: Revision) -> Result<()> {
    let (before, inside, after) = nested(own, "surface")?;
    let is_known = is_shared(inside) || is_built(inside, "exact_spl_sur", revision);
    ensure!(
        before == "rirb" && after == "bbbb" && is_known,
        "a free-form surface has another construction"
    );
    Ok(())
}

fn check_pcurve(own: &[Token], revision: Revision) -> Result<()> {
    let (before, inside, after) = nested(own, "curve over a face")?;
    let is_known = matches!(inside, [Token::Name(kind), Token::Name(poles), ..]
        if kind == "exp_par_cur" && is_poles(poles));
    // the face below the curve stands inside, with its sense and without the head of a record
    let face = inside.iter().position(|value| *value == Token::Open);
    let face = face.and_then(|start| {
        let end = inside.iter().rposition(|value| *value == Token::Close)?;
        inside.get(start + 1..end)
    });
    let is_on_known =
        face.is_some_and(|own| is_shared(own) || is_built(own, "exact_spl_sur", revision));
    ensure!(
        before == "ririb" && after == "ff" && is_known && is_on_known,
        "a curve over a face has another construction"
    );
    Ok(())
}

/// The construction that Fusion stores around the poles of an edge that no feature made
fn exact_curve(poles: impl IntoIterator<Item = Token>, revision: Revision) -> Entity {
    let name = |text: &str| Token::Name(text.to_owned());
    let mut curve = vec![
        Token::Open,
        name("exact_int_cur"),
        Token::Int(revision.number()),
        Token::Choice(0),
    ];
    curve.extend(poles);
    // the fit tolerance of an exact curve, then no surfaces and no curves on them
    curve.push(Token::Real(0.0));
    curve.extend(["null_surface", "null_surface", "nullbs", "nullbs"].map(name));
    curve.extend([const { Token::Is(false) }; 2]);
    curve.extend([const { Token::Int(0) }; 4]);
    // the descending range means that none was recorded
    curve.extend([
        Token::Is(true),
        Token::Real(1.0),
        Token::Is(true),
        Token::Real(0.0),
    ]);
    curve.extend([const { Token::Choice(0) }; 2]);
    curve.push(Token::Close);
    curve.extend([const { Token::Is(false) }; 2]);
    curve
}

#[cfg(test)]
mod tests {
    use super::super::kernel::TextWidth;
    use super::*;

    const REVISION: Revision = Revision::MEASURED;

    fn record(kind: &str, form: &str) -> Entity {
        let mut parts: Vec<_> = kind.split('-').map(str::to_owned).collect();
        let last = parts.pop().unwrap();
        let mut own: Entity = parts.into_iter().map(Token::Base).collect();
        own.push(Token::Name(last));
        own.extend(form.chars().map(|letter| match letter {
            'r' => Token::Ref(-1),
            'i' => Token::Int(-1),
            'b' => Token::Is(false),
            // a sine and a cosine of the same angle
            'f' => Token::Real(0.5_f64.sqrt()),
            'p' => Token::Place([0.0; 3]),
            'w' => Token::Way([0.0, 0.0, 1.0]),
            't' => Token::Text(TextWidth::One, FAMILIES[0].to_vec()),
            other => panic!("no value for {other}"),
        }));
        own
    }

    #[test]
    fn every_short_form_becomes_a_known_one_and_stays() {
        for (kind, short, marks) in OPEN_ENDED {
            let mut own = record(kind, short);
            assert!(check(&own, REVISION).is_err(), "{kind} is too short");
            normalize(&mut own, REVISION).unwrap();
            let once = own.clone();
            assert_eq!(own.len(), record(kind, short).len() + marks);
            normalize(&mut own, REVISION).unwrap();
            assert_eq!(own, once, "{kind}");
        }
        for (kind, form) in FORMS {
            let mut own = record(kind, form);
            normalize(&mut own, REVISION).unwrap();
            assert_eq!(own, record(kind, form));
        }
        let mut region = record("region", "rirrrr");
        normalize(&mut region, REVISION).unwrap();
        assert_eq!(region, record("lump", "rirrrr"));
        let mut head = record("asmheader", "t");
        normalize(&mut head, REVISION).unwrap();
        assert_eq!(head, record("asmheader", "rit"));
    }

    #[test]
    fn records_in_unknown_forms_are_refused() {
        for (kind, form) in [
            ("wire", "rirrrr"),
            ("transform", "ri"),
            ("rgb_color-st-attrib", "rirrrfff"),
            ("plane-surface", "rirpwwbb"),
            ("cone-surface", "rirpwwfbbff"),
            ("sphere-surface", "rirpfw"),
            ("torus-surface", "rirpwff"),
            ("region", "rirrr"),
            ("asmheader", "tt"),
            ("face", "rirrrrrrb"),
            ("delta_state", "iiirrrrrbiriirriii"),
            ("ATTRIB_CUSTOM-attrib", "rirrrtf"),
            ("", ""),
        ] {
            let mut own = if kind.is_empty() {
                Entity::new()
            } else {
                record(kind, form)
            };
            let is_fine = kind == "delta_state";
            assert_eq!(
                normalize(&mut own, REVISION).is_ok(),
                is_fine,
                "{kind} {form}"
            );
        }
        assert!(check_state("iiirrrrrbiriirriiri").is_err());
        let mut family = record("ATTRIB_CUSTOM-attrib", "rirrrt");
        family[7] = Token::Text(TextWidth::One, b"other_def".to_vec());
        assert!(normalize(&mut family, REVISION).is_err());
    }

    #[test]
    fn numbers_that_make_no_round_face_are_refused() {
        let mut cone = record("cone-surface", "rirpwwfbbfffb");
        normalize(&mut cone, REVISION).unwrap();
        let sine = cone.iter().position(|own| matches!(own, Token::Real(_)));
        let sine = sine.unwrap() + 3;
        cone[sine] = Token::Real(0.1);
        assert!(check(&cone, REVISION).is_err());
        cone[sine] = Token::Real(f64::NAN);
        assert!(check(&cone, REVISION).is_err());
        for kind in ["sphere-surface", "torus-surface"] {
            let (_, form) = FORMS.iter().find(|(own, _)| *own == kind).unwrap();
            let mut own = record(kind, form);
            for value in &mut own {
                if let Token::Real(value) = value {
                    *value = 0.0;
                }
            }
            assert!(check(&own, REVISION).is_err(), "{kind}");
        }
    }

    #[test]
    fn a_curve_is_built_by_the_kernel_that_the_stream_names() {
        let bare = || {
            let mut own = record("intcurve-curve", "rirb");
            own.extend([Token::Name("nubs".to_owned()), Token::Int(1)]);
            own
        };
        let mut own = bare();
        normalize(&mut own, REVISION).unwrap();
        assert_eq!(own[8], Token::Int(REVISION.number()));
        let newer = Revision::new(23200).unwrap();
        assert!(check(&own, newer).is_err(), "another kernel built it");
        let mut own = bare();
        normalize(&mut own, newer).unwrap();
        assert_eq!(own[8], Token::Int(23200));
    }
}
