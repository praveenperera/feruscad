//! The record forms of a kernel stream that Fusion 2707.1.38 opens
//!
//! The format library writes some records shorter than Fusion reads them. Every record is matched
//! against the forms that it may have before and after that is repaired, and one that has neither
//! is refused

use eyre::{Result, bail, ensure};

use super::super::Unsupported;
use super::kernel::{Entity, Revision, Token, history_section_prefix_len, name, values};

/// How a record becomes one that Fusion opens
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Repair {
    /// It is one already
    None,
    /// The head of the stream lacks the two values that all records start with
    AddRecordHead,
    /// The kernel calls a region a lump
    CallLump,
    /// So many flags at the end say that a direction has no bound
    AddOpenBounds(usize),
    /// Poles without the construction around them, which start at this value
    WrapPoles(usize),
}

/// The values that all entities start with: attributes, a number and a history
const HEAD: &str = "rir";

/// The values that all attributes start with: those of [`HEAD`], where the last is the next attribute,
/// then the one before and the owner
const ATTRIBUTE: &str = "rirrr";

/// A letter for each value, for comparison with the forms below
fn letter(value: &Token) -> char {
    match value {
        Token::Int(_) => 'i',
        Token::Real(_) => 'd',
        Token::Text(..) => 's',
        Token::Is(_) => 'b',
        Token::Ref(_) => 'r',
        Token::Name(_) | Token::Base(_) => 'n',
        Token::Open => '{',
        Token::Close => '}',
        Token::Place(_) => 'p',
        Token::Way(_) => 'w',
        Token::Choice(_) => 'e',
        Token::Flat(_) => 'f',
        Token::Other(..) => '?',
    }
}

/// How many bounds the values are, each of which is a flag with a number behind it when it is set
fn bounds(mut values: &[Token]) -> Option<usize> {
    let mut count = 0;
    loop {
        values = match values {
            [] => return Some(count),
            [Token::Is(false), rest @ ..] | [Token::Is(true), Token::Real(_), rest @ ..] => rest,
            _ => return None,
        };
        count += 1;
    }
}

/// The values behind the nested value that they start with
fn behind_nested(values: &[Token]) -> Option<&[Token]> {
    let mut depth = 0_usize;
    for (at, value) in values.iter().enumerate() {
        match value {
            Token::Open => depth += 1,
            Token::Close => depth = depth.checked_sub(1)?,
            _ if depth == 0 => return None,
            _ => {}
        }
        if depth == 0 {
            return Some(&values[at + 1..]);
        }
    }
    None
}

/// An unbounded shape with its own values, then as many bounds as its parameters have ends
fn bounded(letters: &str, values: &[Token], own: &str, ends: usize) -> Option<Repair> {
    let head = format!("{HEAD}{own}");
    let rest = letters.starts_with(&head).then(|| &values[head.len()..])?;
    match bounds(rest)? {
        0 => Some(Repair::AddOpenBounds(ends)),
        count if count == ends => Some(Repair::None),
        _ => None,
    }
}

/// Whether a construction is one that Fusion opens: its name, and the revision of the stream
fn is_construction(values: &[Token], kinds: &[&str], revision: Revision) -> bool {
    match values {
        [Token::Open, Token::Name(kind), Token::Int(number), ..] if kind == "ref" => *number >= 0,
        [Token::Open, Token::Name(kind), Token::Int(own), ..] => {
            kinds.contains(&kind.as_str()) && *own == revision.number()
        }
        _ => false,
    }
}

/// What a record of a kind needs, or nothing when it has no known form
fn repair(kind: &str, values: &[Token], revision: Revision) -> Result<Option<Repair>> {
    let letters: String = values.iter().map(letter).collect();
    let is = |forms: &[&str]| {
        let known = forms.iter().any(|own| letters == format!("{HEAD}{own}"));
        known.then_some(Repair::None)
    };
    Ok(match kind {
        "asmheader" if letters == "s" => Some(Repair::AddRecordHead),
        "asmheader" => (letters == "ris").then_some(Repair::None),
        "region" => is(&["rrr"]).map(|_| Repair::CallLump),
        "body" | "lump" | "loop" => is(&["rrr"]),
        "shell" => is(&["rrrrr"]),
        "face" => is(&["rrrrrbb", "rrrrrbbb"]),
        "coedge" => is(&["rrrrbrir"]),
        "edge" => is(&["rdrdrrbs"]),
        "vertex" => is(&["rir"]),
        "point" => is(&["p"]),
        "transform" => (letters == "wwwwdbbb").then_some(Repair::None),
        "plane-surface" => bounded(&letters, values, "pwwb", 4),
        "cone-surface" => bounded(&letters, values, "pwwdbbdddb", 4),
        "sphere-surface" => bounded(&letters, values, "pdwwb", 4),
        "torus-surface" => bounded(&letters, values, "pwddwb", 4),
        "straight-curve" => bounded(&letters, values, "pw", 2),
        "ellipse-curve" => bounded(&letters, values, "pwwd", 2),
        "intcurve-curve" => match values {
            [_, _, _, Token::Is(_), Token::Name(poles), ..]
                if letters.starts_with("rirbn") && ["nubs", "nurbs"].contains(&poles.as_str()) =>
            {
                Some(Repair::WrapPoles(4))
            }
            [_, _, _, Token::Is(_), nested @ ..] if letters.starts_with("rirb{") => {
                let is_known = is_construction(nested, &["exact_int_cur"], revision)
                    && behind_nested(nested).and_then(bounds) == Some(2);
                is_known.then_some(Repair::None)
            }
            _ => None,
        },
        "spline-surface" => match values {
            [_, _, _, Token::Is(_), nested @ ..] if letters.starts_with("rirb{") => {
                let is_known = is_construction(nested, &["exact_spl_sur"], revision)
                    && behind_nested(nested).and_then(bounds) == Some(4);
                is_known.then_some(Repair::None)
            }
            _ => bail!(Unsupported(
                "Fusion cannot open the stored form of a free-form surface, use STEP for this part"
                    .into()
            )),
        },
        "pcurve" => match values {
            [_, _, _, Token::Int(0), Token::Is(_), nested @ ..]
                if letters.starts_with("ririb{n") =>
            {
                let rest = behind_nested(nested);
                let is_known = nested.get(1) == Some(&Token::Name("exp_par_cur".to_owned()))
                    && matches!(rest, Some([Token::Real(_), Token::Real(_)]));
                is_known.then_some(Repair::None)
            }
            _ => None,
        },
        "ATTRIB_CUSTOM-attrib" | "string_attrib-name_attrib-gen-attrib" | "rgb_color-st-attrib" => {
            letters.starts_with(ATTRIBUTE).then_some(Repair::None)
        }
        "Begin-of-ASM-History-Data-history_stream" => {
            (letters == "iiiirrrr").then_some(Repair::None)
        }
        "delta_state" => {
            (letters.is_empty() || letters.starts_with("iiirrrrrb")).then_some(Repair::None)
        }
        "End-of-ASM-data" => letters.is_empty().then_some(Repair::None),
        _ => None,
    })
}

/// Brings a record into the form that Fusion opens, or fails when it has none
pub fn finish(entity: &mut Entity, revision: Revision) -> Result<()> {
    ensure!(!entity.is_empty(), "the record is empty");
    let start = history_section_prefix_len(entity);
    let kind = name(&entity[start..]);
    ensure!(
        start < entity.len(),
        "the end of the history is its own record"
    );
    ensure!(!kind.is_empty(), "the record has no name");
    let own = values(&entity[start..]);
    let first = entity.len() - own.len();
    let Some(needed) = repair(&kind, own, revision)? else {
        let letters: String = own.iter().map(letter).collect();
        bail!("no known form of {kind} has the values {letters}");
    };
    match needed {
        Repair::None => {}
        Repair::AddRecordHead => {
            entity.splice(first..first, [Token::Ref(-1), Token::Int(-1)]);
        }
        Repair::CallLump => entity[first - 1] = Token::Name("lump".to_owned()),
        Repair::AddOpenBounds(count) => {
            entity.extend(std::iter::repeat_n(Token::Is(false), count));
        }
        Repair::WrapPoles(at) => {
            let poles = entity.split_off(first + at);
            entity.extend(exact_curve(poles, revision));
        }
    }
    let own = values(&entity[start..]);
    ensure!(
        repair(&name(&entity[start..]), own, revision)? == Some(Repair::None),
        "a repaired {kind} still has another form"
    );
    Ok(())
}

/// The construction that Fusion stores around the poles of an edge that no feature made
fn exact_curve(poles: impl IntoIterator<Item = Token>, revision: Revision) -> Entity {
    let name = |text: &str| Token::Name(text.to_owned());
    let mut curve = vec![
        Token::Open,
        name("exact_int_cur"),
        revision.token(),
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

    const REVISION: u32 = 22_800;

    fn record(kind: &str, own: Vec<Token>) -> Entity {
        let mut names: Vec<Token> = kind.split('-').map(|n| Token::Base(n.into())).collect();
        let last = names.len() - 1;
        names[last] = Token::Name(kind.rsplit('-').next().unwrap().into());
        names.extend(own);
        names
    }

    fn headed(kind: &str, own: Vec<Token>) -> Entity {
        let head = vec![Token::Ref(-1), Token::Int(-1), Token::Ref(-1)];
        record(kind, [head, own].concat())
    }

    fn finished(mut own: Entity) -> Result<Entity> {
        let revision = Revision::from(REVISION);
        finish(&mut own, revision)?;
        let once = own.clone();
        finish(&mut own, revision)?;
        assert_eq!(own, once, "a finished record stays as it is");
        Ok(own)
    }

    fn place() -> Token {
        Token::Place([0.0; 3])
    }

    fn way() -> Token {
        Token::Way([0.0, 0.0, 1.0])
    }

    #[test]
    fn every_unbounded_shape_gets_its_open_bounds() {
        let (is, real) = (Token::Is(false), Token::Real(1.0));
        let cone = [
            vec![place(), way(), way(), real.clone(), is.clone(), is.clone()],
            vec![real.clone(), real.clone(), real.clone(), is.clone()],
        ];
        for (kind, own, ends) in [
            ("plane-surface", vec![place(), way(), way(), is.clone()], 4),
            ("cone-surface", cone.concat(), 4),
            (
                "sphere-surface",
                vec![place(), real.clone(), way(), way(), is.clone()],
                4,
            ),
            (
                "torus-surface",
                vec![
                    place(),
                    way(),
                    real.clone(),
                    real.clone(),
                    way(),
                    is.clone(),
                ],
                4,
            ),
            ("straight-curve", vec![place(), way()], 2),
            (
                "ellipse-curve",
                vec![place(), way(), way(), real.clone()],
                2,
            ),
        ] {
            let bare = headed(kind, own);
            let mut expected = bare.clone();
            expected.extend(std::iter::repeat_n(is.clone(), ends));
            assert_eq!(finished(bare.clone()).unwrap(), expected, "{kind}");

            let mut half = bare.clone();
            half.push(is.clone());
            assert!(finished(half).is_err(), "{kind} with one bound");
            let short = bare[..bare.len() - 1].to_vec();
            assert!(finished(short).is_err(), "{kind} without its last value");
        }
    }

    #[test]
    fn the_head_of_a_stream_and_its_lumps_are_repaired() {
        let text = Token::Text(TextWidth::One, b"228.0".to_vec());
        assert_eq!(
            finished(record("asmheader", vec![text.clone()])).unwrap(),
            record("asmheader", vec![Token::Ref(-1), Token::Int(-1), text])
        );
        let own = vec![Token::Ref(-1), Token::Ref(3), Token::Ref(1)];
        assert_eq!(
            finished(headed("region", own.clone())).unwrap(),
            headed("lump", own)
        );
    }

    #[test]
    fn bare_poles_are_wrapped_with_the_revision_of_their_stream() {
        let poles = vec![Token::Name("nubs".into()), Token::Int(1)];
        let bare = headed("intcurve-curve", [vec![Token::Is(false)], poles].concat());
        let own = finished(bare).unwrap();
        assert_eq!(own[6], Token::Open);
        assert_eq!(own[7], Token::Name("exact_int_cur".into()));
        assert_eq!(own[8], Token::Int(REVISION.into()));
        assert_eq!(own[10..12], [Token::Name("nubs".into()), Token::Int(1)]);

        let mut foreign = own;
        foreign[8] = Token::Int(23_100);
        assert!(finished(foreign).is_err(), "another revision");
    }

    #[test]
    fn a_record_without_a_known_form_is_refused() {
        for (own, reason) in [
            (
                headed("wire", vec![Token::Ref(-1)]),
                "no known form of wire",
            ),
            (headed("body", vec![Token::Ref(1)]), "no known form of body"),
            (Vec::new(), "empty"),
            (vec![Token::Int(1)], "no name"),
        ] {
            let error = finished(own).unwrap_err().to_string();
            assert!(error.contains(reason), "{error}");
        }
    }
}
