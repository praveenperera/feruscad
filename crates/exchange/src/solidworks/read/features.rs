//! Assembly archives can describe changes to the components' saved solids

use eyre::{Result, bail, ensure};
use feruscad_kernel::check_budget;

#[derive(Clone, Copy)]
pub(super) enum Archive {
    Document,
    Resolved,
}

// geometry changes and unreadable evidence are errors, never clear results
#[derive(Default)]
pub(super) enum Check {
    #[default]
    Unchecked,
    CheckedClear,
}

enum Class {
    Bookkeeping,
    Geometry,
    Unknown,
}

impl Class {
    fn parse(name: &str) -> Self {
        match name {
            "moReference_c"
            | "moReferenceChain_c"
            | "moReferencePattern_c"
            | "moExtFeature_c"
            | "moExtFeatureList_c"
            | "moLocalLPattern_c"
            | "moLocalCirPattern_c"
            | "moPatternParam_c"
            | "moLPatternData_c"
            | "moCirPatternData_c"
            | "moLPatternItemId_c"
            | "moCirPatternItemId_c"
            | "moMateInPlace"
            | "moMateCoordinate"
            | "moMatePath"
            | "moMateSlot"
            | "moMateSymmetric"
            | "moMateWidth"
            | "moMateGearDim_c"
            | "moMateLimitDistanceDim_c"
            | "moMateLimitPlanarAngleDim_c"
            | "moAssembly_c"
            | "moAssemblyTimings_c"
            | "moConfigurationMgr_c"
            | "moPartConfiguration_c"
            | "moUnitComponent_c"
            | "moChainComponent_c"
            | "moContextChainComponent_c"
            | "moContextUnitComponent_c"
            | "moGroupedComponentsFolder_c"
            | "moCommentsFolder_c"
            | "moFavoriteFolder_c"
            | "moHistoryFolder_c"
            | "moHistoryFeatItemData_c"
            | "moSelectionSetFolder_c"
            | "moSensorFolder_c"
            | "moDocsFolder_c"
            | "moDetailCabinet_c"
            | "moNotesAreaFtrFolder_c"
            | "moSurfaceBodyFolder_c"
            | "moSolidBodyFolder_c"
            | "moInkMarkupFolder_c"
            | "moEqnFolder_c"
            | "moMaterialFolder_c"
            | "moFtrFolder_c"
            | "moRefPlane_c"
            | "moRefAxis_c"
            | "moDefaultRefPlnData_c"
            | "moOriginProfileFeature_c"
            | "moMateReferenceGroupFolder_c"
            | "moPosGroupFolder_c"
            | "moMateGroup_c"
            | "moMateCoincident"
            | "moMateConcentric"
            | "moMateParallel"
            | "moMatePerpendicular"
            | "moMateTangent"
            | "moMateDistanceDim_c"
            | "moMatePlanarAngleDim_c"
            | "moMateAnalysisData_c"
            | "moMateEntityHelpData_c"
            | "moMateLock"
            | "moCompFeature_c"
            | "moCompRefPlane_c"
            | "moCompVertex_c"
            | "moCompFace_c"
            | "moCompEdge_c"
            | "moCompSolidBody_c"
            | "moCompSurfaceBody_c"
            | "moFaceRef_c"
            | "moEdgeRef_c"
            | "moVertexRef_c"
            | "moFilletSurfIdRep_c"
            | "moWzdHoleSurfIdRep_c"
            | "moMirPatternSurfIdRep_c"
            | "moSurfaceIdRep_c"
            | "moEndFaceSurfIdRep_c"
            | "moEndFace3IntSurfIdRep_c"
            | "moFromSktEntSurfIdRep_c"
            | "moFromSktEnt3IntSurfIdRep_c"
            | "moFR_c"
            | "moExtObject_c"
            | "moCStringHandle_c"
            | "moFavoriteHandle_c"
            | "moLengthParameter_c"
            | "moAngleParameter_c"
            | "moFeatureDimHandle_c"
            | "moDisplayDistanceDim_c"
            | "moDisplayAngularDim_c"
            | "AngleDim_c"
            | "ParallelPlaneDistanceDim_c"
            | "moConfigTableFolder_c"
            | "moNativeConfigurationTableFeature_c"
            | "moProfileFeature_c"
            | "moSketchChain_c"
            | "moSketchRegion_c"
            | "moSketchExtRef_w"
            | "moCompSketchEntHandle_c"
            | "moPointBackedUpData_c"
            | "sgSketch"
            | "sgPointHandle"
            | "sgLineHandle"
            | "sgExtEnt_c"
            | "sgPntPntDist" => Self::Bookkeeping,
            "moExtrusion_c" | "moICE_c" | "moCut_c" | "moCutThin_c" | "moBoss_c"
            | "moBossThin_c" | "moRevCut_c" | "moRevCutThin_c" | "moRevolution_c"
            | "moRevolutionThin_c" | "moSweep_c" | "moSweepCut_c" | "moSurfCut_c"
            | "moBlendCut_c" | "moCombineBodies_c" | "moMirrorSolid_c" | "moShell_c"
            | "moCavity_c" | "moBody_c" | "moBaseBody_c" | "moDeleteBody_c"
            | "moMoveCopyBody_c" | "Fillet_c" | "VarFillet_c" | "Chamfer_c" | "moHoleWzd_c"
            | "moWeld_c" | "moWeldMemberFeat_c" | "moHole_c" | "moBlend_c" | "moNetBlend_c"
            | "moThicken_c" | "moSweepThread_c" | "moDome_c" | "moRib_c" | "moDraft_c"
            | "moEmboss_c" | "moBending_c" | "moDelFace_c" | "moMoveFace_c" | "moReplaceFace_c"
            | "moSculpt_c" | "moLPattern_c" | "moCirPattern_c" | "moMirrorPattern_c"
            | "moCurvePattern_c" | "moSketchPattern_c" | "moAPattern_c" => Self::Geometry,
            _ => Self::Unknown,
        }
    }
}

// an MFC new-class tag carries a schema and a counted identifier. The
// marker also occurs inside scalar fields, including negative integers
fn declaration(data: &[u8]) -> Result<Option<&str>> {
    let [255, 255, lo, hi, n, 0, rest @ ..] = data else {
        return Ok(None);
    };
    if [*lo, *hi] == [255, 255] || !(1..=63).contains(n) {
        return Ok(None);
    }
    if rest
        .first()
        .is_some_and(|b| !b.is_ascii_alphabetic() && *b != b'_')
    {
        return Ok(None);
    }
    let name = rest
        .get(..usize::from(*n))
        .ok_or_else(|| eyre::eyre!("truncated assembly-level class"))?;
    ensure!(
        name.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_'),
        "damaged assembly-level class"
    );
    Ok(Some(std::str::from_utf8(name)?))
}

impl Check {
    pub fn archive(&mut self, kind: Archive, active: bool, data: &[u8]) -> Result<()> {
        if matches!(kind, Archive::Document) {
            ensure!(
                declaration(data)? == Some("moAssembly_c"),
                "unsupported assembly geometry"
            );
        }
        let mut found = false;
        for (at, marker) in data.windows(2).enumerate() {
            if at.is_multiple_of(16384) {
                check_budget()?;
            }
            if marker == b"PS" && data[at..].starts_with(b"PS\0\0") {
                bail!("assembly-level Parasolid geometry");
            }
            if marker == [255, 255]
                && let Some(name) = declaration(&data[at..])?
            {
                match Class::parse(name) {
                    Class::Bookkeeping => found = true,
                    Class::Geometry => bail!("assembly-level {name} feature"),
                    // configuration archives also contain view, lighting, unit and document records
                    Class::Unknown if matches!(kind, Archive::Document) => (),
                    Class::Unknown => bail!("unknown assembly-level class {name}"),
                }
            }
        }
        ensure!(found, "unrecognized assembly-level feature archive");
        // Config-N document archives omit cut/hole classes in saved files, so only
        // the active configuration's ResolvedFeatures can mark the assembly clear
        if matches!(kind, Archive::Resolved) && active {
            *self = Self::CheckedClear;
        }
        Ok(())
    }

    pub fn xml(&mut self, authoritative: bool, nodes: &[super::xml::Element<'_>]) -> Result<()> {
        for node in nodes {
            check_budget()?;
            for label in [
                Some(node.tag),
                node.get("Type"),
                node.get("swType"),
                node.get("swFeatureType"),
            ]
            .into_iter()
            .flatten()
            {
                let lower = label.to_ascii_lowercase();
                ensure!(
                    ![
                        "cut",
                        "weld",
                        "hole",
                        "extrusion",
                        "extrude",
                        "boss",
                        "cavity",
                        "fillet",
                        "chamfer",
                        "revolution",
                        "revolve",
                        "sweep",
                        "mirror",
                        "shell",
                        "combine"
                    ]
                    .iter()
                    .any(|kind| lower.contains(kind)),
                    "assembly-level {label} feature"
                );
            }
        }
        // an empty KeyWords root or Features index without entries does not prove no cuts exist
        if authoritative
            && nodes
                .iter()
                .skip(1)
                .any(|node| node.parent == Some(0) && node.tag != "Configuration")
        {
            *self = Self::CheckedClear;
        }
        Ok(())
    }
}
