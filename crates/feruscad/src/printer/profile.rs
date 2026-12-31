//! Profiles of printers, as `docs/printers.md` tells people to write them

use std::collections::HashSet;
use std::ops::RangeInclusive;

use feruscad_units::{Angle, Length};

use super::{
    BED_RANGE, BIAS, BIAS_RANGE, BLOCKED, BLOCKED_RANGE, BRIDGE_RANGE, BedEdges, BedMargin,
    BlockedArea, Fit, HOLE_RANGE, LAYER_RANGE, MARGIN, MARGIN_RANGE, Margin, Material,
    NOZZLE_RANGE, OVERHANG_RANGE, Printer, PrinterSource, RELIEF_RANGE, Setting, exclude,
    gap_range, out_of_order,
};
use crate::fault::{Fault, FaultCode, Result};
use crate::json::Json;
use crate::text::cut;

/// What a profile says about its own form
const FORMAT: &str = "kit-printer";

/// The most bytes in a profile
const MOST_BYTES: usize = 1_000_000;

/// The longest name, in bytes
const LONGEST_NAME: usize = 100;

fn refused(reason: impl Into<String>) -> Fault {
    Fault::new(FaultCode::BadFile, "printer profile", reason)
}

fn stray(name: &str) -> Fault {
    refused(format!(
        "it has {:?}, which is no part of a printer profile",
        cut(name)
    ))
}

/// The fields of an object, each there once
fn fields(what: &str, value: Json) -> Result<Vec<(String, Json)>> {
    let Json::Object(fields) = value else {
        return Err(refused(format!("{what} is not an object in braces")));
    };
    let mut seen = HashSet::new();
    match fields.iter().find(|(name, _)| !seen.insert(name.as_str())) {
        Some((name, _)) => Err(refused(format!("{what} has {:?} twice", cut(name)))),
        None => Ok(fields),
    }
}

/// Takes a number that is within its range
fn number(name: &str, value: &Json, range: RangeInclusive<f64>, unit: &str) -> Result<f64> {
    let Some(x) = value.as_number() else {
        return Err(refused(format!("{name:?} is not a number")));
    };
    if !range.contains(&x) {
        let (least, most) = range.into_inner();
        return Err(refused(format!(
            "{name:?} is {x}, outside its range from {least} to {most} {unit}"
        )));
    }
    // no value is a zero below zero
    Ok(x + 0.0)
}

fn read_source(name: &str, value: &Json) -> Result<PrinterSource> {
    match value.as_text() {
        Some("default") => Ok(PrinterSource::Default),
        Some("manufacturer_spec") => Ok(PrinterSource::ManufacturerSpec),
        Some("estimate") => Ok(PrinterSource::Estimate),
        Some("measured") => Ok(PrinterSource::Measured),
        Some("measured_variation") => Ok(PrinterSource::MeasuredVariation),
        _ => Err(refused(format!("{name:?} has an unknown source"))),
    }
}

/// A bare number in an older profile carries no evidence of measurement
fn setting<T>(
    name: &str,
    value: Json,
    range: RangeInclusive<f64>,
    unit: &str,
    convert: fn(f64) -> T,
) -> Result<Setting<T>> {
    let read = |v: &Json| number(name, v, range.clone(), unit).map(convert);
    if !matches!(value, Json::Object(_)) {
        return read(&value).map(Setting::estimate);
    }
    let mut quantity = None;
    let mut source = None;
    for (key, item) in fields(name, value)? {
        match key.as_str() {
            "value" => quantity = Some(read(&item)?),
            "source" => {
                source = Some(read_source(name, &item)?);
            }
            _ => return Err(stray(&format!("{name}.{key}"))),
        }
    }
    Ok(Setting {
        value: quantity.ok_or_else(|| refused(format!("{name:?} has no value")))?,
        source: source.ok_or_else(|| refused(format!("{name:?} has no source")))?,
    })
}

fn take(name: &str, value: Json, range: RangeInclusive<f64>) -> Result<Setting> {
    setting(name, value, range, "mm", Length::mm)
}

/// One margin for all edges, or an object with those that have one
fn margin(value: Json) -> Result<Margin> {
    let mut edges = [None; 4];
    if matches!(&value, Json::Object(items) if !items.iter().any(|(key, _)| key == "value" || key == "source"))
    {
        let names = BedMargin::ZERO.named();
        for (edge, value) in fields(&format!("{MARGIN:?}"), value)? {
            let name = format!("{MARGIN}.{edge}");
            let i = names
                .iter()
                .position(|(key, _)| *key == edge)
                .ok_or_else(|| stray(&name))?;
            edges[i] = Some(take(&name, value, MARGIN_RANGE)?);
        }
    } else {
        edges.fill(Some(take(MARGIN, value, MARGIN_RANGE)?));
    }
    let [left, right, front, back] = edges.map(|own| own.map_or(Length::ZERO, |s| s.value));
    let value = BedMargin::edges(BedEdges {
        left,
        right,
        front,
        back,
    })
    .map_err(|e| refused(e.reason.clone()))?;
    Ok(Margin {
        value,
        sources: edges.map(|own| own.map(|s| s.source)),
    })
}

/// A list of rectangles, each with all four distances and one source for them
fn blocked(value: Json) -> Result<Vec<Setting<BlockedArea>>> {
    let Json::List(areas) = value else {
        return Err(refused(format!("{BLOCKED:?} is not a list in brackets")));
    };
    let read = |(i, value)| blocked_area(&format!("{BLOCKED}.{i}"), value);
    areas.into_iter().enumerate().map(read).collect()
}

fn blocked_area(name: &str, value: Json) -> Result<Setting<BlockedArea>> {
    let mut sides = ["min_x", "max_x", "min_y", "max_y"].map(|side| (side, None));
    let mut source = PrinterSource::Estimate;
    for (field, value) in fields(&format!("{name:?}"), value)? {
        let own = format!("{name}.{field}");
        if field == "source" {
            source = read_source(name, &value)?;
            continue;
        }
        let side = sides.iter_mut().find(|(side, _)| *side == field);
        let (_, by) = side.ok_or_else(|| stray(&own))?;
        *by = Some(Length::mm(number(&own, &value, BLOCKED_RANGE, "mm")?));
    }
    let given = |(side, by): (&str, Option<Length>)| {
        by.ok_or_else(|| refused(format!("{name:?} has no {side:?}")))
    };
    let [min_x, max_x, min_y, max_y] = sides.map(given);
    let value = BlockedArea::new([min_x?, max_x?], [min_y?, max_y?])
        .map_err(|e| refused(format!("{name:?}: {}", e.reason)))?;
    Ok(Setting { value, source })
}

pub(super) fn read(text: &str) -> Result<Printer> {
    if text.len() > MOST_BYTES {
        return Err(refused(format!("it has more than {MOST_BYTES} bytes")));
    }
    let root = Json::parse(text).map_err(|e| refused(format!("it is not JSON: {e}")))?;
    let mut printer = Printer::unmeasured();
    let (mut is_known, mut has_version) = (false, false);
    for (key, value) in fields("the file", root)? {
        match key.as_str() {
            "format" => {
                if value.as_text() != Some(FORMAT) {
                    return Err(refused(format!("its \"format\" is not \"{FORMAT}\"")));
                }
                is_known = true;
            }
            "version" => {
                if !value.is_whole(1) {
                    return Err(refused(
                        "it has another version. This program reads version 1",
                    ));
                }
                has_version = true;
            }
            "name" => printer.name = Some(name(&value)?),
            "bed_mm" => {
                for (side, value) in fields("\"bed_mm\"", value)? {
                    let name = format!("bed_mm.{side}");
                    let place = ["width", "depth", "height"]
                        .iter()
                        .position(|known| *known == side)
                        .ok_or_else(|| stray(&name))?;
                    printer.bed[place] = take(&name, value, BED_RANGE)?;
                }
            }
            "fits_mm" => {
                for (class, value) in fields("\"fits_mm\"", value)? {
                    let name = format!("fits_mm.{class}");
                    let fit = Fit::ALL.into_iter().find(|fit| fit.as_str() == class);
                    let fit = fit.ok_or_else(|| stray(&name))?;
                    printer.gaps[fit as usize] = take(&name, value, gap_range(fit))?;
                }
            }
            "hole_allowance_mm" => printer.hole = take(&key, value, HOLE_RANGE)?,
            "first_layer" => {
                for (field, value) in fields("\"first_layer\"", value)? {
                    let name = format!("first_layer.{field}");
                    match field.as_str() {
                        "relief_mm" => printer.relief = take(&name, value, RELIEF_RANGE)?,
                        "height_mm" => printer.layer = take(&name, value, LAYER_RANGE)?,
                        _ => return Err(stray(&name)),
                    }
                }
            }
            MARGIN => printer.margin = Some(margin(value)?),
            BLOCKED => printer.blocked = blocked(value)?,
            "nozzle_mm" => {
                printer.nozzle = Some(take(&key, value, NOZZLE_RANGE)?);
            }
            "max_overhang_deg" => {
                printer.overhang = Some(setting(
                    &key,
                    value,
                    OVERHANG_RANGE,
                    "degrees",
                    Angle::degrees,
                )?);
            }
            "max_bridge_mm" => {
                printer.bridge = Some(take(&key, value, BRIDGE_RANGE)?);
            }
            BIAS => {
                for (material, value) in fields(&format!("{BIAS:?}"), value)? {
                    let name = format!("{BIAS}.{material}");
                    let known = Material::ALL.into_iter().find(|m| m.as_str() == material);
                    let known = known.ok_or_else(|| stray(&name))?;
                    let by = take(&name, value, BIAS_RANGE)?;
                    printer.bias[known as usize] = Some(by);
                }
            }
            _ => return Err(stray(&key)),
        }
    }
    if !is_known {
        return Err(refused(format!("it has no \"format\": \"{FORMAT}\"")));
    }
    if let Some((i, before)) = out_of_order(&printer.gaps) {
        // a default beside a measured value is the likely cause, so both are named
        return Err(refused(format!(
            "the gap for {}, {} mm, is smaller than for {}, {} mm. Give all four fits",
            Fit::ALL[i],
            printer.gaps[i].value.in_mm(),
            Fit::ALL[before],
            printer.gaps[before].value.in_mm(),
        )));
    }
    if !has_version {
        return Err(refused("it has no \"version\": 1"));
    }
    // the bed may come after its margin and its blocked areas in the file, so all are known only here
    printer.with_room().map_err(|e| {
        let what = if e.subject == exclude::SUBJECT {
            format!("{BLOCKED:?}: ")
        } else {
            String::new()
        };
        refused(format!("{what}{}", e.reason))
    })
}

fn name(value: &Json) -> Result<String> {
    let Some(name) = value.as_text() else {
        return Err(refused("its \"name\" is not a text"));
    };
    if name.trim().is_empty() || name.len() > LONGEST_NAME {
        return Err(refused(format!(
            "its \"name\" has from 1 to {LONGEST_NAME} bytes"
        )));
    }
    Ok(name.trim().into())
}
