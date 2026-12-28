//! Assembly archives can describe changes to the components' saved solids

use eyre::{Result, bail, ensure};
use feruscad_kernel::check_budget;

enum Class {
    Bookkeeping,
    Geometry,
    Unknown,
}

impl Class {
    fn parse(name: &str) -> Self {
        match name {
            "moAssembly_c"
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
            | "moFeatureDimHandle_c"
            | "moDisplayDistanceDim_c"
            | "ParallelPlaneDistanceDim_c"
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
            | "moWeld_c" | "moWeldMemberFeat_c" => Self::Geometry,
            _ => Self::Unknown,
        }
    }
}

// an MFC new-class tag carries a schema and a counted identifier. The
// marker also occurs inside scalar fields, including negative integers
fn declaration(data: &[u8]) -> Option<&str> {
    let [255, 255, lo, hi, n, 0, rest @ ..] = data else {
        return None;
    };
    if [*lo, *hi] == [255, 255] || !(1..=63).contains(n) {
        return None;
    }
    let name = rest.get(..usize::from(*n))?;
    if name[0].is_ascii_digit() || !name.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_') {
        return None;
    }
    std::str::from_utf8(name).ok()
}

pub(super) fn check(data: &[u8], config: bool) -> Result<()> {
    if config {
        ensure!(
            declaration(data) == Some("moAssembly_c"),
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
            && let Some(name) = declaration(&data[at..])
        {
            match Class::parse(name) {
                Class::Bookkeeping => found = true,
                Class::Geometry => bail!("assembly-level {name} feature"),
                Class::Unknown => bail!("unknown assembly-level class {name}"),
            }
        }
    }
    ensure!(found, "unrecognized assembly-level feature archive");
    Ok(())
}
