//! Writes a design as a `.f3d` file, and reads such a file back

use std::io::Cursor;

use cadmpeg_codec_f3d::F3dCodec;
use cadmpeg_codec_step::StepCodec;
use cadmpeg_ir::codec::write::{EncodeInput, Encoder, MissingStateForm};
use cadmpeg_ir::codec::{Codec, DecodeOptions};
use cadmpeg_ir::design::feature::FeatureOperation;
use cadmpeg_ir::document::CadIr;
use cadmpeg_ir::geometry::SolvedSurfaceGeometry;
use cadmpeg_ir::report::Severity;
use cadmpeg_ir::report::export::LoweringOutcome;
use color_eyre::eyre::{Result, bail};
use feruscad_files::read_step;
use feruscad_kernel::Tolerance;

/// What to do with steps whose result the writer cannot store
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    /// Keep the finished solid, as one feature without a recipe if need be
    Solid,
    /// Keep the recipe, and roll back the steps without a result
    Recipe,
}

/// Something that did not reach the file as stated
#[derive(Clone, Debug)]
pub struct Loss {
    /// The kind, which stays the same between versions of the library
    pub code: String,
    /// How bad it is
    pub severity: Severity,
    /// The library's explanation
    pub message: String,
}

/// The bytes of a file and the writer's account of them
pub struct Written {
    /// The file
    pub bytes: Vec<u8>,
    /// What became of each step
    pub outcomes: Vec<LoweringOutcome>,
    /// What the file does not hold
    pub losses: Vec<Loss>,
}

/// Writes a design as a file
pub fn write(ir: &CadIr, priority: Priority) -> Result<Written> {
    let form = match priority {
        Priority::Solid => MissingStateForm::GeometryTrue,
        Priority::Recipe => MissingStateForm::HistoryTrue,
    };
    let mut bytes = Vec::new();
    let report = F3dCodec
        .plan(EncodeInput::new(ir, None).with_missing_states(form))?
        .write_to(&mut bytes)?;
    let Some(lowering) = report.lowering() else {
        bail!("the writer gives no account of the steps");
    };
    let outcome = |f: &cadmpeg_ir::design::feature::Feature| {
        let mut rows = lowering.features.iter();
        rows.find(|row| row.source_feature == f.id)
            .map_or(LoweringOutcome::Omitted, |row| row.outcome)
    };
    let outcomes = ir.design.features.iter().map(outcome).collect();
    let losses = report.losses.iter().map(|loss| Loss {
        code: loss.code.to_string(),
        severity: loss.severity,
        message: loss.message.clone(),
    });
    Ok(Written {
        bytes,
        outcomes,
        losses: losses.collect(),
    })
}

/// What a file holds, as the format library reads it
#[derive(Clone, Debug)]
pub struct Contents {
    /// The kinds of the timeline's features in order
    pub features: Vec<String>,
    /// How many relations and dimensions its sketches have
    pub rules: usize,
    /// The names and values of its parameters, in mm for a length
    pub parameters: Vec<(String, f64)>,
    /// How many bodies it shows
    pub bodies: usize,
    /// How many faces they have
    pub faces: usize,
    /// The radii in mm of their cylinders, smallest first
    pub cylinders: Vec<f64>,
    /// The kinds of what the reader did not understand
    pub unread: Vec<String>,
}

/// Reads a file that this or another program wrote
pub fn read(bytes: &[u8]) -> Result<(CadIr, Contents)> {
    let read = F3dCodec.decode(&mut Cursor::new(bytes), &DecodeOptions::default())?;
    let losses = &read.report().losses;
    let unread = losses.iter().map(|loss| loss.code.to_string()).collect();
    let ir = read.into_parts().0;

    let parameters = ir.design.parameters.iter().filter_map(|p| {
        let Some(cadmpeg_ir::design::parameter::ParameterValue::Number(value)) = &p.value else {
            return None;
        };
        Some((p.name.as_ref()?.as_str().to_owned(), value.get()))
    });
    let surfaces = ir.geometry.surfaces.iter();
    let mut cylinders: Vec<f64> = surfaces
        .filter_map(|surface| match surface.geometry.solved()? {
            SolvedSurfaceGeometry::Cylinder(cylinder) => Some(cylinder.radius().get()),
            _ => None,
        })
        .collect();
    cylinders.sort_by(f64::total_cmp);

    let contents = Contents {
        features: ir
            .design
            .features
            .iter()
            .map(|f| kind(&f.definition.operation))
            .collect(),
        rules: ir.design.sketch_constraints.len(),
        parameters: parameters.collect(),
        bodies: ir.geometry.bodies.len(),
        faces: ir.geometry.faces.len(),
        cylinders,
        unread,
    };
    Ok((ir, contents))
}

fn kind(operation: &FeatureOperation) -> String {
    // the names of the variants are all that is wanted, and there are fifty of them
    let text = format!("{operation:?}");
    text.split(['(', ' ', '{'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// Volume in mm³ of the solid of a file that was read, measured by the geometry engine
pub fn volume(ir: &CadIr) -> Result<f64> {
    let mut step = Vec::new();
    StepCodec::default()
        .plan(EncodeInput::new(ir, None))?
        .write_to(&mut step)?;
    let model = read_step(&step, Tolerance::new(1e-4, 0.5)?)?;
    let [body] = model.bodies.as_slice() else {
        bail!("{} bodies where one is expected", model.bodies.len());
    };
    match &body.shape {
        Ok(_) => Ok(body.solid()?.volume()),
        Err(fault) => bail!("the solid of the file: {fault}"),
    }
}
