//! Writes the equations of a part or an assembly into its relation manager
//!
//! A line stores its text, and then both sides as tokens with the values that they had when the file was saved

use super::archive::{Archive, Object};
use super::feature::unit;
use super::formula::{Formula, Name, Term};
use super::graph::{Relations, SizeId};

/// The first word of a token that is a name
const NAME: u32 = 1;
/// The first word of an operator or a number
const SYMBOL: u32 = 8;

/// Writes the handle of a size of a step, with its value in metres
pub type Link<'a> = &'a dyn Fn(&mut Archive, SizeId, f64);

/// The equations and what writes the handles in them
#[derive(Clone, Copy)]
struct Source<'a> {
    relations: &'a Relations,
    link: Link<'a>,
}

/// Writes the manager, or a null pointer if no size follows another
///
/// The settings for drawings that belong at its end have no published layout, so the manager stops at their empty first text
pub fn manager(archive: &mut Archive, relations: &Relations, link: Link<'_>) {
    let source = Source { relations, link };
    let equations = relations.equations();
    if equations.is_empty() {
        archive.u16(0);
        return;
    }
    archive.open("moRelMgr_c");
    archive.u16(equations.len() as u16);
    for (set, formula) in equations {
        relation(archive, source, set, formula);
    }
    archive.u16(0);
    // the first field of the settings. Without it a reader takes the next object for the end of the last equation
    archive.text("");
}

fn relation(archive: &mut Archive, source: Source<'_>, set: &Name, formula: &Formula) {
    let relation = archive.open("moRelation_c");
    let name = format!("\"{set}\"");
    archive.text(&format!("{name} = {}", formula.text()));
    // the second byte says that the sides are stored as tokens
    for byte in [0, 2, 0, 0, 0, 0] {
        archive.byte(byte);
    }

    archive.open("moRelEquationSide_c");
    archive.u16(1);
    value(archive, source, set, Side::Assigned, 0);
    archive.text(&name);
    archive.words(&[0, 1]);
    archive.refer(relation);

    side(archive, source, formula, relation);

    archive.u32(0);
    archive.text("");
}

/// The right side, which ends the chain of sides
fn side(archive: &mut Archive, source: Source<'_>, formula: &Formula, relation: Object) {
    archive.open("moRelEquationSide_c");
    archive.u16(1 + 2 * formula.rest().len() as u16);
    let mut at = term(archive, source, formula.first(), 0);
    for (operator, right) in formula.rest() {
        let from = at + 1;
        archive.open("moRelOperator_c");
        word(archive, operator.sign(), SYMBOL, from);
        at = term(archive, source, right, from + 2);
    }
    archive.text(&formula.text());
    archive.words(&[0, 0]);
    archive.refer(relation);
    archive.u16(0);
}

/// Writes one operand that starts at the character `at`, and gives the place after it
fn term(archive: &mut Archive, source: Source<'_>, term: &Term, at: u32) -> u32 {
    match term {
        Term::Of(name) => value(archive, source, name, Side::Read, at),
        Term::Length(_) | Term::Angle(_) | Term::Number(_) => {
            archive.open("moRelValue_c");
            word(archive, &term.to_string(), SYMBOL, at);
        }
    }
    at + term.to_string().len() as u32
}

/// Which side of an equation a name stands on
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    /// The left one, which gets its value
    Assigned,
    /// The right one, which reads it
    Read,
}

/// A reference to a size or a parameter, with its value
fn value(archive: &mut Archive, source: Source<'_>, name: &Name, side: Side, at: u32) {
    let value = source.relations.value(name);
    let value = value.expect("`Relations::solve` checks every name");
    match name {
        Name::Size(size) => {
            archive.open("moRelDimension_c");
            archive.u32(0);
            archive.open("moDimRefWrapper_c");
            archive.f64s([value / 1000.0]);
            // the handle of a sketch dimension in an equation goes on with parts of the sketch, whose layout is unknown
            if size.owner().is_step() {
                (source.link)(archive, *size, value / 1000.0);
            }
        }
        // the dimension stands in the mate list. How an equation refers to it there has no known layout
        Name::Gap(_) | Name::Turn(_) => {
            archive.open("moRelDimension_c");
            archive.u32(0);
            archive.open("moDimRefWrapper_c");
            archive.f64s([if matches!(name, Name::Gap(_)) {
                value / 1000.0
            } else {
                value.to_radians()
            }]);
        }
        Name::Parameter(_) => {
            archive.open("moRelGlobalVar_c");
            archive.u16(0);
            archive.open("moGlobalVarRefWrapper_c");
            archive.open("moCompGlobalVar_c");
            // no body holds a variable
            unit(archive, 0, 0);
            // the stored number has no unit, so it stands in the unit of the document
            archive.text(&match side {
                Side::Assigned => String::new(),
                Side::Read => value.to_string(),
            });
        }
    }
    word(archive, &format!("\"{name}\""), NAME, at);
}
/// A token's text, its kind and its place in the side. The meaning of the last word is unknown
fn word(archive: &mut Archive, text: &str, lead: u32, at: u32) {
    archive.text(text);
    archive.words(&[lead, at, at + text.len() as u32, 0]);
}
