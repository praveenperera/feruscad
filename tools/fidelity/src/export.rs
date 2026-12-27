use std::sync::Arc;

use color_eyre::{Result, eyre::eyre};
use feruscad::{Area, Body, Design, Exceptions, Filament, Part, Printer};
use feruscad_files::{
    FcstdBody, FcstdBodyReport, FcstdModel, FcstdPaint, FcstdPart, FixedReason, History,
    IgesAssembly, RoundFaces, StepChild, StepGroup, StepPart, StepSchema, write_fcstd, write_glb,
    write_iges, write_obj, write_step,
};
use feruscad_kernel::{FileMesh, Painted};

use crate::cases::Case;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    Ap214,
    Ap242,
    Iges,
    History,
    Fixed,
    ThreeMf,
    Glb,
    Stl,
    Obj,
    Dxf,
    Svg,
}

impl Format {
    pub const SOLIDS: [Self; 9] = [
        Self::Ap214,
        Self::Ap242,
        Self::Iges,
        Self::History,
        Self::Fixed,
        Self::ThreeMf,
        Self::Glb,
        Self::Stl,
        Self::Obj,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Ap214 => "ap214",
            Self::Ap242 => "ap242",
            Self::Iges => "iges",
            Self::History => "fcstd-history",
            Self::Fixed => "fcstd-fixed",
            Self::ThreeMf => "3mf",
            Self::Glb => "glb",
            Self::Stl => "stl",
            Self::Obj => "obj",
            Self::Dxf => "dxf",
            Self::Svg => "svg",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Ap214 | Self::Ap242 => "step",
            Self::History | Self::Fixed => "FCStd",
            _ => self.id(),
        }
    }
}

#[derive(Default)]
pub(crate) struct Export {
    pub bytes: Vec<u8>,
    pub faces: Option<usize>,
    pub facets: Option<usize>,
    pub bodies: Vec<FcstdBodyReport>,
}

pub(crate) fn write(case: &Case, format: Format) -> Result<Export> {
    let name = case.id.parse()?;
    let group = StepGroup {
        name: "assembly".parse()?,
        children: vec![StepChild::Part(StepPart {
            name,
            shape: &case.shape,
            places: case.places.clone(),
        })],
    };
    let mut out = Export::default();
    out.bytes = match format {
        Format::Ap214 | Format::Ap242 => {
            let schema = if format == Format::Ap214 {
                StepSchema::Ap214
            } else {
                StepSchema::Ap242
            };
            let file = write_step(&group, RoundFaces::Exact, schema)?;
            out.faces = Some(file.faces);
            out.facets = Some(file.curved.facets);
            file.into_text().into_bytes()
        }
        Format::Iges => {
            let mut assembly = IgesAssembly::new();
            for (i, &place) in case.places.iter().enumerate() {
                assembly.place(case.label(i).parse()?, &case.shape, place);
            }
            let file = write_iges(&assembly)?;
            out.faces = Some(file.report.faces);
            out.facets = Some(file.report.faceted);
            file.into_text().into_bytes()
        }
        Format::History | Format::Fixed => {
            let solid = Arc::new(case.shape.solid().clone());
            let fixed = History::fixed(solid.clone(), FixedReason::Imported);
            let history = if format == Format::Fixed {
                &fixed
            } else {
                &case.history
            };
            let paint = case
                .shape
                .color()
                .map_or(FcstdPaint::Plain, |main| FcstdPaint::Faces { main });
            let parts = case
                .places
                .iter()
                .enumerate()
                .map(|(i, &place)| {
                    Ok(FcstdPart {
                        name: case.label(i).parse()?,
                        place,
                        bodies: vec![FcstdBody {
                            name: case.id.parse()?,
                            solid: &solid,
                            history,
                            paint,
                        }],
                    })
                })
                .collect::<Result<_>>()?;
            let file = write_fcstd(&FcstdModel {
                name: "assembly".parse()?,
                parts,
            })?;
            out.bodies = file.bodies;
            file.bytes
        }
        Format::Glb => write_glb(&group)?.into_bytes(),
        Format::ThreeMf => assembly(case)?,
        Format::Stl => FileMesh::new(case.occurrences()?.iter().map(Painted::solid))?.to_stl(),
        Format::Obj => {
            let parts = case
                .occurrences()?
                .iter()
                .enumerate()
                .map(|(i, p)| Ok((case.label(i).parse()?, p.solid().clone())))
                .collect::<Result<Vec<_>>>()?;
            write_obj(&parts)?.into_bytes()
        }
        Format::Dxf | Format::Svg => unreachable!("drawing"),
    };
    Ok(out)
}

fn assembly(case: &Case) -> Result<Vec<u8>> {
    let inks = case
        .colors()
        .into_iter()
        .enumerate()
        .map(|(i, c)| Filament::new(i as u32 + 1, &format!("ink-{i}"), c.into()))
        .collect::<feruscad::Result<Vec<_>>>()?;
    let mut parts = Vec::new();
    for (i, shape) in case.occurrences()?.into_iter().enumerate() {
        let name = case.label(i);
        parts.push(
            if inks.is_empty() {
                Part::new(&name, &shape.solid().clone().into())?
            } else {
                let body = Body::painted(&name, &shape.into(), &inks)?;
                Part::of_bodies(&name, vec![body])?
            }
            .with_least_contact(Area::mm2(0.))?,
        );
    }
    let design = Design::new(&Printer::unmeasured(), parts, vec![], vec![])?.with_name("sample")?;
    let verified = design
        .verify(&Exceptions::none())
        .map_err(|e| eyre!("{e}"))?;
    verified
        .files()?
        .into_iter()
        .find(|f| f.path() == "assembly.3mf")
        .map(|f| f.bytes().to_vec())
        .ok_or_else(|| eyre!("missing assembly.3mf"))
}
