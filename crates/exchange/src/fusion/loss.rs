//! What each loss that the decoder reports means for the saved solids and their places
//!
//! The decoder states a loss as a code, a taxonomy and a severity. A code that is not known here stops
//! an import, as does one of the history that the decoder calls an error

use cadmpeg_ir::report::{
    Severity,
    loss::{LossNote, LossTaxonomy},
};

/// What a loss takes away from an import
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loss {
    /// A body that the file has and the model lacks
    MissingBody,
    /// A file that this one refers to
    MissingMember,
    /// A place that may be another one
    MissingPlacement,
    /// Something that this version does not know, or a failure in the middle of the history
    Unknown,
    /// Nothing of a saved solid or its place, but the inventory names it
    Notice,
    /// Nothing at all
    Harmless,
}

/// What the import knows about the file apart from its losses
#[derive(Clone, Copy, Debug)]
pub struct Found {
    /// Whether a solved free-form surface is there
    pub has_solved_splines: bool,
    /// Whether the archive has mesh containers, which are listed on their own
    pub has_listed_meshes: bool,
}

/// A part of a design that its saved solids do not need
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum History {
    Appearance,
    Constraint,
    Dimension,
    Feature,
    Material,
    Parameter,
    Sketch,
    Timeline,
    WorkPlane,
}

impl History {
    fn of(code: &str) -> Option<Self> {
        let (family, detail) = code.split_once('.')?;
        Some(match family {
            "appearance" => Self::Appearance,
            "constraint" => Self::Constraint,
            "dimension" => Self::Dimension,
            "feature" => Self::Feature,
            "material" => Self::Material,
            "parameter" => Self::Parameter,
            "sketch" => Self::Sketch,
            "design" if detail.starts_with("sketch-") => Self::Sketch,
            "history" | "timeline" => Self::Timeline,
            "work-plane" => Self::WorkPlane,
            _ => return None,
        })
    }

    /// What a loss in this part means. The curves and references of a sketch are no part of a solid,
    /// but those of anything else may be
    fn loss(self, taxonomy: LossTaxonomy, severity: Severity) -> Loss {
        match severity {
            Severity::Error | Severity::Blocking => return Loss::Unknown,
            Severity::Info | Severity::Warning => {}
        }
        match (taxonomy, self) {
            (
                LossTaxonomy::AppearanceReduced
                | LossTaxonomy::AttributesNotTransferred
                | LossTaxonomy::DecodeDiagnostic
                | LossTaxonomy::FeatureHistoryRetained
                | LossTaxonomy::MaterialNotTransferred
                | LossTaxonomy::MetadataNotTransferred
                | LossTaxonomy::ParametricRecordOmitted
                | LossTaxonomy::RecordNotTyped,
                _,
            )
            | (
                LossTaxonomy::GeometryNotTransferred | LossTaxonomy::ReferenceGraphNotClosed,
                Self::Sketch,
            ) => Loss::Notice,
            _ => Loss::Unknown,
        }
    }
}

/// The one code of cadmpeg 0.7.17 that covers records of any kind, each with how many there are
#[derive(Debug, PartialEq, Eq)]
struct Untyped<'a>(Vec<(&'a str, usize)>);

impl<'a> Untyped<'a> {
    // the note has no field for the kinds, so its one sentence is read in full or not at all
    fn read(message: &'a str) -> Option<Self> {
        let (total, kinds) = message
            .strip_suffix('.')?
            .split_once(" solved-record application/refinement record(s) were not transferred: ")?;
        let kinds: Vec<_> = kinds
            .split(", ")
            .map(|kind| {
                let (name, count) = kind.split_once('=')?;
                Some((name, count.parse().ok()?))
            })
            .collect::<Option<_>>()?;
        let sum: usize = kinds.iter().map(|(_, count)| count).sum();
        (total.parse() == Ok(sum)).then_some(Self(kinds))
    }

    // a free-form surface that no operation made is solved all the same
    fn are_solved_surfaces(&self) -> bool {
        self.0
            .iter()
            .all(|(kind, _)| *kind == "cached-procedural-surface-untyped")
    }
}

/// Whether a note about the tables of operations tells only that some name no occurrence. The same code
/// also stands for a table and an occurrence that state different places
fn are_unused_tables(message: &str) -> bool {
    let of_a_part = message.strip_prefix("xref ");
    let own = of_a_part.and_then(|own| own.rsplit_once(": "));
    let count = own.map_or(message, |(_, own)| own).strip_suffix(
        " operation table(s) have no unique admitted direct occurrence frame; they stay native",
    );
    count.is_some_and(|count| count.parse::<usize>().is_ok())
}

impl Loss {
    /// The meaning of a loss of a file with these other things in it
    pub fn of(note: &LossNote, found: Found) -> Self {
        let code = note.code.local_code();
        match code {
            "assembly.operation-table-pose-native" if are_unused_tables(&note.message) => {
                Self::Harmless
            }
            "geometry.solved-record-untyped"
                if found.has_solved_splines
                    && Untyped::read(&note.message)
                        .is_some_and(|kinds| kinds.are_solved_surfaces()) =>
            {
                Self::Notice
            }
            "mesh.container-missing" if found.has_listed_meshes => Self::Harmless,
            _ => Self::of_code(code).unwrap_or_else(|| {
                History::of(code).map_or(Self::Unknown, |part| {
                    part.loss(note.code.taxonomy(), note.severity)
                })
            }),
        }
    }

    /// The meaning of the codes that name a body, a place or a carrier, whatever their severity is
    fn of_code(code: &str) -> Option<Self> {
        Some(match code {
            "xref.member-missing" | "xref.member-undecoded" | "assembly.components-external" => {
                Self::MissingMember
            }
            "geometry.brep-blob-undecoded"
            | "design.body-binding-unresolved"
            | "mesh.container-undecoded"
            | "mesh.inline-undecoded"
            | "mesh.container-missing"
            | "mesh.body-unjoined"
            | "mesh.container-unjoined"
            | "mesh.record-unjoined" => Self::MissingBody,
            "assembly.joint-activation-assumed"
            | "assembly.joint-motion-record-assumed"
            | "assembly.local-occurrence-current-pose"
            | "assembly.local-occurrence-envelope-superseded"
            | "assembly.local-occurrence-path-pose"
            | "assembly.local-occurrence-path-pose-superseded"
            | "assembly.occurrence-visibility-native"
            | "assembly.operation-table-pose"
            | "assembly.operation-table-pose-superseded"
            | "assembly.saved-free-edge-body-unowned"
            | "design.body-physical-material-unresolved"
            | "design.bodyless-carrier"
            | "design.history-only-body-omitted"
            | "design.mesh-only-untransferred"
            | "geometry.nurbs-curve-carrier"
            | "geometry.nurbs-surface-carrier"
            | "mesh.attribute-not-transferred"
            | "mesh.body-bytes-uninterpreted"
            | "mesh.body-words-native"
            | "mesh.collection-words-native"
            | "mesh.component-flag-uninterpreted"
            | "mesh.face-groups-assumed"
            | "mesh.guid-bytes-uninterpreted"
            | "mesh.inline-current-assumed"
            | "mesh.inline-frame-assumed"
            | "mesh.operation-records-native"
            | "mesh.owner-bytes-uninterpreted"
            | "mesh.scope-prefix-uninterpreted"
            | "mesh.texture-unresolved"
            | "mesh.vertex-precision-reduced"
            | "mesh.wrapper-bytes-uninterpreted"
            | "source.unindexed-records-retained"
            | "xref.contained-pose"
            | "xref.owned-pose"
            | "xref.placement-current-pose"
            | "xref.placement-superseded"
            | "xref.placement-metadata-native" => Self::Notice,
            "assembly.local-occurrence-unplaced"
            | "assembly.local-occurrence-current-pose-ambiguous"
            | "assembly.local-occurrence-path-pose-disagrees"
            | "assembly.local-occurrence-path-pose-unresolved"
            | "assembly.operation-table-pose-disagrees"
            | "assembly.operation-table-pose-native"
            | "assembly.component-insert-order-unknown"
            | "assembly.component-insert-unplaced"
            | "xref.cycle"
            | "xref.current-pose-ambiguous"
            | "xref.occurrence-unplaced"
            | "xref.owner-unresolved"
            | "xref.placement-identity-assumed"
            | "xref.placement-pose-unstated"
            | "xref.placement-undecoded" => Self::MissingPlacement,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use cadmpeg_ir::report::loss::{LossKind, LossNamespace};

    use super::*;

    const NOTHING: Found = Found {
        has_solved_splines: false,
        has_listed_meshes: false,
    };

    fn note(code: &str, taxonomy: LossTaxonomy, severity: Severity, message: &str) -> LossNote {
        let namespace = LossNamespace::new("f3d").unwrap();
        LossNote::new(LossKind::namespaced(namespace, code, taxonomy), message)
            .with_severity(severity)
    }

    fn plain(code: &str) -> Loss {
        let taxonomy = LossTaxonomy::FeatureHistoryRetained;
        Loss::of(&note(code, taxonomy, Severity::Warning, ""), NOTHING)
    }

    #[test]
    fn resolved_poses_are_distinct_from_dropped_occurrences() {
        for (code, loss) in [
            ("xref.placement-current-pose", Loss::Notice),
            ("xref.placement-superseded", Loss::Notice),
            ("assembly.occurrence-visibility-native", Loss::Notice),
            ("xref.contained-pose", Loss::Notice),
            ("xref.owned-pose", Loss::Notice),
            ("geometry.nurbs-surface-carrier", Loss::Notice),
            ("feature.thread-detail-native", Loss::Notice),
            ("history.future-step-omitted", Loss::Notice),
            ("design.sketch-derivation-source-assumed", Loss::Notice),
            ("work-plane.offset-native", Loss::Notice),
            ("assembly.local-occurrence-unplaced", Loss::MissingPlacement),
            (
                "assembly.operation-table-pose-disagrees",
                Loss::MissingPlacement,
            ),
            (
                "assembly.operation-table-pose-native",
                Loss::MissingPlacement,
            ),
            ("xref.placement-identity-assumed", Loss::MissingPlacement),
            ("xref.member-missing", Loss::MissingMember),
            ("xref.member-undecoded", Loss::MissingMember),
            ("assembly.components-external", Loss::MissingMember),
            ("geometry.brep-blob-undecoded", Loss::MissingBody),
            ("mesh.container-missing", Loss::MissingBody),
            ("geometry.unknown-surface", Loss::Unknown),
            ("topology.unknown-shell", Loss::Unknown),
            ("design.unknown-reference", Loss::Unknown),
            ("mesh.unknown-error", Loss::Unknown),
            ("unknown.diagnostic", Loss::Unknown),
            ("featureless", Loss::Unknown),
        ] {
            assert_eq!(plain(code), loss, "{code}");
        }
    }

    #[test]
    fn a_new_serious_loss_of_the_history_stops_an_import() {
        use LossTaxonomy as Of;
        for (code, taxonomy, severity, loss) in [
            (
                "feature.new",
                Of::FeatureHistoryRetained,
                Severity::Warning,
                Loss::Notice,
            ),
            (
                "feature.new",
                Of::FeatureHistoryRetained,
                Severity::Error,
                Loss::Unknown,
            ),
            (
                "history.new",
                Of::RecordNotTyped,
                Severity::Blocking,
                Loss::Unknown,
            ),
            (
                "feature.new",
                Of::TopologyNotTransferred,
                Severity::Warning,
                Loss::Unknown,
            ),
            (
                "history.new",
                Of::GeometryNotTransferred,
                Severity::Warning,
                Loss::Unknown,
            ),
            (
                "parameter.new",
                Of::IntegrityFailure,
                Severity::Info,
                Loss::Unknown,
            ),
            (
                "sketch.new",
                Of::GeometryNotTransferred,
                Severity::Warning,
                Loss::Notice,
            ),
        ] {
            let own = note(code, taxonomy, severity, "");
            assert_eq!(
                Loss::of(&own, NOTHING),
                loss,
                "{code} {taxonomy} {severity}"
            );
        }
    }

    #[test]
    fn only_solved_surfaces_may_lack_their_operation() {
        let of = |message: &str, has_solved_splines| {
            let taxonomy = LossTaxonomy::RecordNotTyped;
            let own = note(
                "geometry.solved-record-untyped",
                taxonomy,
                Severity::Warning,
                message,
            );
            let found = Found {
                has_solved_splines,
                ..NOTHING
            };
            Loss::of(&own, found)
        };
        let message = "2 solved-record application/refinement record(s) were not transferred: cached-procedural-surface-untyped=2.";
        assert_eq!(of(message, true), Loss::Notice);
        assert_eq!(of(message, false), Loss::Unknown);
        for other in [
            message.replace("=2.", "=2, other=1."),
            message.replace("=2.", "=1."),
            message.replace("=2.", "=1, other=1."),
            "new words".to_owned(),
        ] {
            assert_eq!(of(&other, true), Loss::Unknown, "{other}");
        }
    }

    #[test]
    fn a_table_that_names_no_occurrence_moves_nothing() {
        let of = |message: &str| {
            let taxonomy = LossTaxonomy::MetadataNotTransferred;
            let code = "assembly.operation-table-pose-native";
            Loss::of(&note(code, taxonomy, Severity::Info, message), NOTHING)
        };
        assert_eq!(
            of(
                "2 operation table(s) have no unique admitted direct occurrence frame; they stay native"
            ),
            Loss::Harmless
        );
        for other in [
            "occurrence 1: the component-path record of its containing chain states another pose than its operation table and takes precedence",
            "occurrence 1: 2 operation table(s) have no unique admitted direct occurrence frame; they stay native",
        ] {
            assert_eq!(of(other), Loss::MissingPlacement, "{other}");
        }
    }

    #[test]
    fn a_mesh_container_that_is_listed_on_its_own_is_not_lost_again() {
        let own = note(
            "mesh.container-missing",
            LossTaxonomy::AssetNotTransferred,
            Severity::Warning,
            "",
        );
        let found = Found {
            has_listed_meshes: true,
            ..NOTHING
        };
        assert_eq!(Loss::of(&own, found), Loss::Harmless);
    }
}
