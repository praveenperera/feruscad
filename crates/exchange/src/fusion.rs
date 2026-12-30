//! Read Fusion assemblies and write checked part archives

mod archive;
mod assembly;
mod history;
mod writer;
pub(super) use archive::detect;
pub use history::*;
pub use writer::{
    FusionAssembly, FusionEditability, FusionExport, FusionExportError, FusionOccurrence,
    RefusedPart, write_fusion, write_fusion_assembly, write_fusion_fixed,
};

use crate::{
    ExchangeError, Format, Inventory, Item, Model, Outcome, Transfer, exact::ExactAssembly,
    geometry,
};
use cadmpeg_codec_f3d::F3dCodec;
use cadmpeg_ir::{
    Codec,
    index::ModelIndex,
    report::{
        Severity,
        loss::{LossKind, LossNote, LossTaxonomy},
    },
    tessellation::Tessellation,
    topology::BodyKind,
};
use eyre::{OptionExt, Result, ensure};
use std::{collections::HashMap, io::Cursor};

/// What a loss of the decoder says about the solids and where they stand
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Loss {
    /// A body may be missing
    MissingBody,
    /// A linked design is missing
    MissingMember,
    /// Something that no row of the table explains. It could be about a body or its place
    Unknown,
    /// The solids and their places are complete without it
    Notice,
}

/// Every loss of the pinned decoder that tells which data is missing or that a saved solid can do
/// without, by its code and the kind that the decoder gives it
///
/// Its enum of codes is not public. So a code counts only together with its kind, and one that is not
/// here stops the import. These are left out on purpose, although they are about the history alone:
/// `feature.face-recipe-work-exceeded`, `feature.recipe-search-budget-exceeded`,
/// `history.binding-budget-exceeded` and `history.binding-work-exceeded`, which say that the decoder
/// gave up, `history.record-framing-failed`, which says that it lost its place in the records, and
/// `history.rollback-unread` and `history.rollback-bound-unread`, after which nobody knows which steps
/// are active
const LOSSES: &[(Loss, LossTaxonomy, &str)] = &[
    (
        Loss::MissingMember,
        LossTaxonomy::AssemblyComponentsExternal,
        "assembly.components-external xref.member-missing xref.member-undecoded",
    ),
    (
        Loss::MissingBody,
        LossTaxonomy::AssetNotTransferred,
        "mesh.body-unjoined mesh.container-missing mesh.container-unjoined",
    ),
    (
        Loss::MissingBody,
        LossTaxonomy::DecodeDiagnostic,
        "mesh.container-undecoded mesh.inline-undecoded",
    ),
    (
        Loss::MissingBody,
        LossTaxonomy::GeometryNotTransferred,
        "geometry.brep-blob-undecoded",
    ),
    (
        Loss::MissingBody,
        LossTaxonomy::RecordNotTyped,
        "mesh.record-unjoined",
    ),
    (
        Loss::MissingBody,
        LossTaxonomy::ReferenceGraphNotClosed,
        "design.body-binding-unresolved",
    ),
    (
        Loss::Notice,
        LossTaxonomy::AppearanceReduced,
        "appearance.body-display-assumed appearance.body-opacity-native \
         appearance.body-override-precedence-assumed appearance.body-override-superseded \
         appearance.extrude-scope-color-omitted appearance.occurrence-appearance-assumed \
         appearance.occurrence-appearance-native appearance.visual-token-assumed \
         material.body-appearance-owner-assumed material.body-appearance-unread \
         material.body-presentation-version-assumed material.face-appearance-ambiguous \
         material.face-appearance-unread material.face-appearance-unresolved",
    ),
    (
        Loss::Notice,
        LossTaxonomy::AssemblyComponentsExternal,
        "xref.placement-superseded",
    ),
    (
        Loss::Notice,
        LossTaxonomy::AssemblyPlacementsNotTransferred,
        "assembly.local-occurrence-envelope-superseded assembly.saved-free-edge-body-unowned",
    ),
    (
        Loss::Notice,
        LossTaxonomy::AttributesNotTransferred,
        "appearance.decal-definition-unresolved appearance.decal-image-unresolved \
         appearance.decal-placement-layout-assumed appearance.decal-placement-normal-assumed \
         appearance.decal-placement-orientation-assumed appearance.reference-image-flag-assumed \
         assembly.occurrence-visibility-native feature.construction-name-composed \
         feature.edge-group-members-lost feature.edge-reference-lost \
         mesh.attribute-not-transferred mesh.texture-unresolved \
         sketch.name-composed-from-feature-ordinal work-plane.display-name-ambiguous \
         work-plane.display-name-undecoded",
    ),
    (
        Loss::Notice,
        LossTaxonomy::CarrierSummary,
        "design.bodyless-carrier geometry.nurbs-curve-carrier geometry.nurbs-surface-carrier",
    ),
    (
        Loss::Notice,
        LossTaxonomy::DecodeDiagnostic,
        "design.sketch-derivation-history-assumed design.sketch-derivation-mode-native \
         design.sketch-derivation-source-assumed design.sketch-derivation-source-native \
         design.sketch-dimension-unbound design.sketch-entity-native \
         design.sketch-locus-ambiguous design.sketch-locus-unplaced design.sketch-relation-native \
         design.sketch-relation-single-point sketch.curve-region-boundary \
         sketch.curve-unprofiled-selected sketch.derivation-undecoded \
         sketch.spatial-construction-assumed",
    ),
    (
        Loss::Notice,
        LossTaxonomy::FeatureHistoryRetained,
        "assembly.joint-activation-assumed assembly.joint-motion-record-assumed \
         design.history-only-body-omitted dimension.frame-interval-assumed dimension.unprojected \
         feature.align-construction-unparsed feature.align-envelope-unparsed \
         feature.align-identity-assumed feature.align-motion-assumed \
         feature.align-operands-unresolved feature.base-feature-null-flag-assumed \
         feature.base-feature-state-body-assumed feature.base-feature-suffix-run-order-assumed \
         feature.base-flange-side-assumed feature.bend-line-owner-order-assumed \
         feature.bend-stationary-role-assumed feature.body-design-link-assumed \
         feature.body-history-incomplete feature.body-history-owner-unresolved \
         feature.body-history-unread feature.body-tail-slot-assumed feature.body-tail-unbound \
         feature.boundary-fill-tools-assumed feature.box-offset-frame-assumed \
         feature.box-support-flags-assumed feature.box-support-frame-assumed \
         feature.chamfer-set-conflict feature.chamfer-set-layout-assumed \
         feature.circular-pattern-axis-links-native feature.circular-pattern-controls-assumed \
         feature.combine-component-destination-assumed feature.combine-kept-tools-cut-assumed \
         feature.combine-kept-tools-join-assumed feature.combine-middle-list-omitted-assumed \
         feature.combine-named-tail-prologue-assumed feature.combine-operand-list-refused \
         feature.combine-operation-entries-assumed feature.combine-prologue-assumed \
         feature.combine-tool-consumption-assumed feature.combine-tool-external-body-unbound \
         feature.combine-tool-external-final-state-assumed \
         feature.component-insert-frame-form-assumed feature.component-insert-membership-assumed \
         feature.consumed-body-slot-assumed feature.contour-cached-owner-distance-assumed \
         feature.contour-distance-database-unit-assumed feature.contour-inline-thickness-assumed \
         feature.contour-material-scalar-factor-assumed \
         feature.contour-owner-vector-direction-assumed feature.contour-rule-radius-assumed \
         feature.contour-settings-rule-reference-assumed \
         feature.contour-vector-owner-distance-role-assumed feature.convert-face-order-assumed \
         feature.convert-rule-assumed feature.coordinate-system-construction-native \
         feature.coordinate-system-frame-unresolved feature.coordinate-system-input-count-assumed \
         feature.cylinder-bodies-unparsed feature.cylinder-local-frame-assumed \
         feature.cylinder-placement-unbound feature.datum-element-unresolved \
         feature.datum-recipe-assumed feature.datum-referenced-face-assumed \
         feature.definition-incomplete feature.delete-face-frame-controls-assumed \
         feature.delete-face-kept-candidate-dropped feature.delete-face-transition-faces-assumed \
         feature.delete-face-unconfirmed feature.derive-source-version-assumed \
         feature.derived-instance-carrier-placement-assumed \
         feature.derived-instance-component-insert-assumed \
         feature.derived-instance-context-transform-assumed \
         feature.derived-instance-definition-unresolved \
         feature.derived-instance-placement-unrepresentable \
         feature.derived-instance-scope-placement-assumed \
         feature.derived-instance-sources-unresolved feature.derived-instance-unplaced-suppressed \
         feature.design-operand-native feature.design-operand-omitted \
         feature.direction-frame-assumed feature.draft-neutral-anchor-assumed \
         feature.draft-parting-controls-partial feature.edge-flange-cached-parameter-assumed \
         feature.edge-flange-parameter-unit-assumed feature.edge-flange-signed-offsets-assumed \
         feature.edge-flange-stored-radius-inside-assumed \
         feature.edge-flange-tangent-datum-assumed feature.edge-operand-interval-assumed \
         feature.edge-recipe-one-side-zero-based-assumed feature.emboss-controls-native \
         feature.emboss-depth-sign-assumed feature.emboss-prefix-unparsed \
         feature.emboss-scalar-owner-assumed feature.extrude-auxiliary-selection-native \
         feature.extrude-direction-by-caps-assumed feature.extrude-extent-native \
         feature.extrude-face-control-assumed feature.extrude-face-recipe-bound-face-assumed \
         feature.extrude-face-recipe-every-name-assumed feature.extrude-limit-face-unresolved \
         feature.extrude-opaque-distance-word-assumed feature.extrude-opposed-normal-assumed \
         feature.extrude-participant-body-unverified feature.extrude-prefix-byte-assumed \
         feature.extrude-profile-cap-faces-inferred \
         feature.extrude-profile-deleted-faces-inferred feature.extrude-profile-face-curved \
         feature.extrude-profile-face-order-assumed feature.extrude-profile-face-search-capped \
         feature.extrude-profile-face-set-disputed feature.extrude-profile-face-side-assumed \
         feature.extrude-profile-group-native feature.extrude-profile-group-union-assumed \
         feature.extrude-profile-sketch-absent feature.extrude-prologue-unparsed \
         feature.extrude-same-side-shape-assumed feature.extrude-shape-target-ordinal-assumed \
         feature.extrude-side-control-assumed feature.extrude-sketch-text-skipped \
         feature.extrude-spatial-profile-start-assumed feature.extrude-start-face-absent-assumed \
         feature.extrude-start-offset-direction-assumed feature.extrude-surface-profile-assumed \
         feature.extrude-symmetric-measure-unstated feature.extrude-target-candidate-assumed \
         feature.extrude-target-direction-assumed feature.extrude-target-disputed \
         feature.extrude-target-offset-assumed feature.extrude-target-option-assumed \
         feature.extrude-target-word-assumed feature.extrude-termination-changed-support-assumed \
         feature.extrude-termination-missing feature.extrude-through-all-controls-assumed \
         feature.extrude-tool-taper-assumed feature.extrude-wall-block-unparsed \
         feature.extrude-zero-side-taper-ignored feature.face-operand-fallback-contradicted \
         feature.face-operand-fallback-replaced-by-recipe-edge \
         feature.face-recipe-design-reference-stale-assumed \
         feature.face-recipe-feature-side-assumed feature.face-recipe-own-name-assumed \
         feature.face-recipe-prior-feature-assumed feature.fillet-cached-parameter-assumed \
         feature.fillet-member-edge-order-assumed feature.fillet-midpoint-order-assumed \
         feature.fillet-offset-side-assumed feature.fillet-padding-assumed \
         feature.fillet-parameter-unit-assumed feature.fillet-run-flag-unread \
         feature.fillet-set-conflict feature.fillet-set-flag-assumed \
         feature.fillet-set-input-unresolved feature.fillet-set-list-native \
         feature.fixed-fillet-assignment-native feature.form-body-references-partial-assumed \
         feature.form-body-registration-unsupported feature.form-cage-binding-ambiguous \
         feature.form-definition-unavailable feature.form-empty-membership-assumed \
         feature.form-foreign-reference-unresolved \
         feature.form-legacy-serializer-membership-assumed \
         feature.form-legacy-serializer-order-assumed feature.form-membership-conflict \
         feature.form-membership-unresolved feature.form-reference-type-conflict \
         feature.form-serializer-reference-unresolved feature.form-source-unavailable \
         feature.form-tracking-fixed-slots-assumed feature.form-tracking-owner-conflict \
         feature.form-tracking-run-unresolved feature.hem-earlier-frame-assumed \
         feature.hem-form-assumed feature.history-body-bounded feature.history-body-undecoded \
         feature.hole-edge-fraction-assumed feature.hole-extent-leading-word-assumed \
         feature.hole-parameters-independent-assumed feature.hole-participant-body-unverified \
         feature.hole-standard-sizing-assumed feature.hole-start-face-assumed \
         feature.hole-suppression-conflict feature.hole-taper-tapped-bore-cylindrical \
         feature.hole-tapped-diameter-stored feature.hole-termination-unresolved \
         feature.hole-thread-minor-diameter-assumed feature.hole-through-all-assumed \
         feature.hole-through-all-body-face-assumed feature.loft-end-condition-assumed \
         feature.loft-lists-unresolved feature.loft-merge-flag-assumed \
         feature.loft-point-unresolved feature.loft-rail-role-assumed \
         feature.loft-section-ambiguous feature.loft-section-unresolved \
         feature.loft-settings-assumed feature.mesh-combine-version-assumed \
         feature.mesh-cut-side-assumed feature.mesh-import-state-assumed \
         feature.mesh-source-whole-body-assumed feature.mirror-origin-plane-frame-assumed \
         feature.mirror-plane-work-plane-assumed feature.mirror-work-plane-frame-assumed \
         feature.modify-state-assumed feature.modify-table-assumed \
         feature.modify-unlisted-groups-assumed feature.move-face-matrix-assumed \
         feature.move-face-prologue-assumed feature.move-face-scope-references-assumed \
         feature.move-face-selection-unbound feature.move-face-type-assumed \
         feature.move-face-type-conflict feature.move-scope-references-assumed \
         feature.move-transform-assumed feature.move-transform-identity-assumed \
         feature.move-transform-mode-assumed feature.move-transform-prefix-assumed \
         feature.move-transform-references-assumed feature.native-value-omitted \
         feature.no-result-active-assumed feature.occurrence-path-unresolved \
         feature.offset-faces-candidates-assumed feature.output-body-unbound \
         feature.output-state-chain-unbound feature.owned-body-pairing-assumed \
         feature.paste-sources-unresolved feature.path-pattern-feature-seed-assumed \
         feature.path-pattern-reordered-settings-assumed \
         feature.path-pattern-settings-frame-assumed feature.path-pattern-start-placement-assumed \
         feature.pattern-feature-seed-substituted feature.pattern-instance-search-capped \
         feature.pattern-optimized-compute-assumed feature.pattern-payload-seed-unconfirmed \
         feature.pick-state-unstored feature.pipe-path-parameterization-assumed \
         feature.point-direction-inputs-unrepresented feature.position-envelope-unparsed \
         feature.position-frame-assumed feature.position-order-assumed \
         feature.profile-after-state-cap-assumed feature.profile-arc-bridge-assumed \
         feature.profile-arrangement-capped feature.profile-arrangement-region-assumed \
         feature.profile-body-circle-rings-assumed feature.profile-cap-carrier-assumed \
         feature.profile-cap-outline-assumed feature.profile-coincident-boundary-assumed \
         feature.profile-coincident-circle-piece-assumed \
         feature.profile-coincident-direction-assumed feature.profile-crossing-loop-assumed \
         feature.profile-crossing-loop-capped feature.profile-crossing-runs-assumed \
         feature.profile-crossing-runs-capped feature.profile-cut-regions-assumed \
         feature.profile-densification-capped feature.profile-entry-kind-assumed \
         feature.profile-hole-boundary-inferred feature.profile-island-absence-assumed \
         feature.profile-join-envelope-capped feature.profile-later-curve-boundary-assumed \
         feature.profile-lengthened-line-assumed feature.profile-line-direction-assumed \
         feature.profile-loop-flags-assumed feature.profile-member-reference-lost \
         feature.profile-partial-entry-assumed feature.profile-parts-outline-assumed \
         feature.profile-piece-partition-assumed feature.profile-polyline-side-assumed \
         feature.profile-region-division-assumed feature.profile-region-hole-inferred \
         feature.profile-region-identities-stale feature.profile-region-unresolved \
         feature.profile-revolve-axis-side-assumed feature.profile-shortest-loop-assumed \
         feature.profile-text-glyphs-assumed feature.profile-text-glyphs-native \
         feature.profile-transition-region-assumed feature.profile-unnamed-split-ignored \
         feature.profile-whole-sketch-assumed feature.rectangular-pattern-construction-native \
         feature.rectangular-pattern-direction-links-native \
         feature.rectangular-pattern-direction-record-disagrees \
         feature.rectangular-pattern-direction-two-record-assumed \
         feature.rectangular-pattern-distance-form-assumed \
         feature.replace-face-flagged-prefix-word-assumed feature.replace-face-frame-assumed \
         feature.replace-face-identity-assumed feature.reverse-normal-body-unverified \
         feature.reverse-normal-link-shared feature.reverse-normal-link-unplaced \
         feature.revolve-axis-sense-assumed feature.revolve-frame-unmatched \
         feature.revolve-layout-assumed feature.revolve-plane-work-plane-assumed \
         feature.rib-wall-control-assumed feature.rib-wall-finish-native \
         feature.scale-frame-length-form-assumed feature.scale-matrix-word-assumed \
         feature.scale-unlisted-groups-assumed feature.scope-envelope-superseded \
         feature.scope-payload-uninterpreted feature.scope-unprojected \
         feature.selection-sketch-or-body-assumed feature.sheet-metal-rule-controls-native \
         feature.sheet-metal-rule-relief-assumed feature.sheet-metal-rule-values-assumed \
         feature.sheet-metal-scope-scalar-not-thickness \
         feature.sheet-metal-settings-mask-order-assumed \
         feature.sheet-metal-settings-slot-role-assumed feature.sheet-thickness-unruled \
         feature.shell-auxiliary-references-native feature.shell-group-roles-assumed \
         feature.shell-removed-face-unresolved feature.shell-removed-faces-assumed \
         feature.shell-table-members-assumed feature.silhouette-split-prefix-unparsed \
         feature.sketch-profile-flags-assumed feature.spatial-profile-transition-assumed \
         feature.sphere-diameter-owner-assumed feature.sphere-diameter-source-assumed \
         feature.sphere-local-frame-assumed feature.sphere-local-matrix-framing-assumed \
         feature.sphere-placement-flags-assumed feature.sphere-placement-frame-assumed \
         feature.sphere-prefix-framing-assumed feature.split-body-face-tool-group-assumed \
         feature.split-face-carrier-type-assumed feature.split-face-groups-unresolved \
         feature.split-face-indexed-operand-assumed feature.split-sketch-normal-assumed \
         feature.split-tool-extension-unresolved feature.split-tool-face-unresolved \
         feature.state-byte-above-one feature.surface-boundary-flag-record-assumed \
         feature.surface-delete-face-first-operand-assumed \
         feature.surface-delete-face-unconfirmed \
         feature.surface-delete-face-wide-prologue-assumed \
         feature.surface-extend-distance-nonpositive feature.surface-extend-method-unresolved \
         feature.surface-offset-group-ordinals-assumed \
         feature.surface-patch-interior-constraint-assumed \
         feature.surface-patch-unnamed-groups-assumed-inactive \
         feature.surface-patch-unordered-reference-runs-assumed \
         feature.surface-ruled-header-assumed feature.surface-ruled-input-assumed \
         feature.surface-untrim-extension-unresolved feature.surface-untrim-frame-assumed \
         feature.surface-untrim-negative-extension-assumed feature.surface-untrim-padding-assumed \
         feature.surface-untrim-stored-loop-groups-assumed \
         feature.surface-untrim-trailing-identity-assumed feature.sweep-rail-turn-assumed \
         feature.sweep-result-mode-inferred feature.thicken-frame-assumed \
         feature.thicken-thickness-unresolved feature.thread-construction-unresolved \
         feature.thread-detail-native feature.thread-end-assumed \
         feature.thread-face-radius-above-major-assumed feature.thread-flag-form-assumed \
         feature.thread-flag-marked-form-assumed feature.thread-full-length-assumed \
         feature.thread-hole-native feature.thread-modeled-entries-absent \
         feature.thread-modeled-flag-assumed feature.thread-suppression-conflict \
         feature.thread-suppression-unbound feature.timeline-null-slot-assumed \
         feature.timeline-owner-competing feature.timeline-owner-unpaired \
         feature.torus-local-frame-assumed feature.torus-placement-flags-assumed \
         feature.torus-placement-frame-assumed feature.torus-position-assumed \
         feature.trim-member-type-assumed feature.unevaluated-state-assumed \
         feature.unfold-all-bends-flag-assumed feature.unfold-material-scalar-factor-assumed \
         feature.unfold-selection-slots-assumed feature.unfold-settings-rule-reference-assumed \
         feature.unstitch-frame-assumed feature.unstitch-prologue-controls-assumed \
         feature.work-axis-binding-unresolved feature.work-axis-candidates-unresolved \
         feature.work-axis-endpoint-tolerance-assumed feature.work-axis-geometry-unrepresentable \
         feature.work-axis-input-null feature.work-axis-input-roles-unchecked \
         feature.work-axis-leading-block-layout-assumed feature.work-axis-legacy-layout-assumed \
         feature.work-axis-nonzero-parameters-solved-assumed \
         feature.work-axis-normal-at-point-roles-assumed \
         feature.work-axis-partial-carrier-solved-assumed feature.work-axis-partial-line-native \
         feature.work-axis-rule-unassigned feature.work-axis-two-point-conflict-solved-assumed \
         feature.work-axis-two-point-operands-unresolved-solved-assumed \
         feature.work-axis-unsupported-version-legacy-layout-assumed \
         history.body-recipe-history-inferred history.derived-base-history-assumed \
         history.edge-continuity-assumed-sharp history.edge-face-member-changed-face-assumed \
         history.edge-first-name-assumed history.edge-history-inferred \
         history.edge-recipe-history-inferred history.edge-selection-deleted-set-assumed \
         history.edge-selection-first-side-pair-assumed history.edge-selection-inferred \
         history.edge-selection-leftover-assumed history.edge-selection-side-neighbor-assumed \
         history.edge-selection-two-clause-tail-assumed \
         history.edge-selection-updated-edge-assumed history.face-slot-identity-assumed \
         history.fillet-edge-ambiguous history.fillet-edge-covering history.fillet-edge-inferred \
         history.fillet-edge-overlap-assumed history.kernel-working-body-omitted \
         history.member-component-unstated history.new-component-form-assumed \
         history.new-component-step-flag-assumed history.new-component-unread \
         history.sketch-owner-assumed history.state-body-consumer-unresolved \
         history.state-body-inherited history.state-body-omitted history.state-held \
         history.state-inferred history.state-member-body-inherited history.state-name-inherited \
         history.state-owner-assumed history.state-poses-assumed history.state-tail-assumed \
         history.state-unread history.states-unread history.sweep-wire-reference-assumed \
         history.timeline-group-nesting-assumed history.timeline-group-unread \
         mesh.inline-current-assumed mesh.inline-frame-assumed \
         parameter.companion-payload-assumed parameter.driven-flag-assumed \
         parameter.expression-unbound parameter.header-flag-uninterpreted \
         parameter.joint-origin-owner-assumed parameter.name-blank \
         parameter.owner-outside-timeline parameter.owner-trailer-flag-uninterpreted \
         parameter.owner-unrecognized parameter.owner-unresolved-omitted parameter.owner-unstored \
         parameter.referenced-design-unscoped parameter.trailer-flag-uninterpreted \
         parameter.unit-untyped parameter.unprojected sketch.curve-unprofiled \
         sketch.curve-unprojected sketch.dimension-native sketch.equal-ellipses-native \
         sketch.fixed-lane-unassigned sketch.fixed-line-unprojected \
         sketch.fixed-point-unprojected sketch.geometry-flag-unprojected \
         sketch.pattern-state-unprojected sketch.placement-unprojected sketch.point-unprojected \
         sketch.profile-search-capped sketch.relation-native sketch.relation-unprojected \
         sketch.surface-unprojected sketch.text-style-unprojected sketch.text-unprojected \
         work-plane.construction-unread work-plane.frame-unbound work-plane.inferred-axis-assumed \
         work-plane.input-roles-unchecked work-plane.offset-parent-inferred \
         work-plane.offset-parent-unread work-plane.three-point-unchecked",
    ),
    (
        Loss::Notice,
        LossTaxonomy::GeometryNotTransferred,
        "design.mesh-only-untransferred sketch.curve-undecoded",
    ),
    (
        Loss::Notice,
        LossTaxonomy::MaterialNotTransferred,
        "material.distance-unit-untyped material.not-transferred",
    ),
    (
        Loss::Notice,
        LossTaxonomy::MeshVertexPrecision,
        "mesh.vertex-precision-reduced",
    ),
    (
        Loss::Notice,
        LossTaxonomy::MetadataNotTransferred,
        "assembly.local-occurrence-current-pose assembly.local-occurrence-path-pose \
         assembly.local-occurrence-path-pose-superseded assembly.operation-table-pose \
         assembly.operation-table-pose-superseded dimension.companion-relation-assumed \
         dimension.frame-relation-assumed dimension.paired-flag-assumed \
         feature.chamfer-angle-reference-assumed feature.chamfer-edge-role-assumed \
         feature.chamfer-fixed-face-group-assumed feature.chamfer-parameter-unit-assumed \
         feature.chamfer-parameter-value-assumed feature.chamfer-reference-face-assumed \
         feature.chamfer-tangent-chain-assumed feature.coil-inferred-axis-assumed \
         feature.coil-short-controls-assumed feature.coil-support-selection-assumed \
         feature.coil-target-members-assumed feature.construction-closing-flag-assumed \
         mesh.body-bytes-uninterpreted mesh.body-words-native mesh.collection-words-native \
         mesh.component-flag-uninterpreted mesh.face-groups-assumed mesh.guid-bytes-uninterpreted \
         mesh.operation-records-native mesh.owner-bytes-uninterpreted \
         mesh.scope-prefix-uninterpreted mesh.wrapper-bytes-uninterpreted \
         sketch.curve-tail-construction-assumed sketch.fixed-arc-assumed \
         sketch.fixed-line-assumed sketch.fixed-point-assumed sketch.offset-one-operand-assumed \
         sketch.origin-assumed sketch.relation-final-byte-assumed xref.contained-pose \
         xref.owned-pose xref.placement-current-pose xref.placement-metadata-native",
    ),
    (
        Loss::Notice,
        LossTaxonomy::RecordNotTyped,
        "dimension.companion-untyped feature.tracking-path-untyped parameter.owner-unparsed \
         source.unindexed-records-retained",
    ),
    (
        Loss::Notice,
        LossTaxonomy::ReferenceGraphNotClosed,
        "design.body-physical-material-unresolved sketch.component-owner-unresolved \
         sketch.container-header-unrecognized sketch.container-undecoded \
         sketch.folder-closing-reference sketch.folder-unprojected \
         sketch.geometry-group-member-unbacklinked sketch.geometry-group-member-unlisted \
         sketch.membership-conflict sketch.owner-conflict sketch.relation-owner-unresolved",
    ),
];

/// Serious losses that still leave every solid complete. A mesh is reported as one that is left out
const SERIOUS_NOTICES: [&str; 1] = ["design.mesh-only-untransferred"];

impl Loss {
    fn of(code: &LossKind, severity: Severity) -> Self {
        if code.namespace() != F3D_LOSSES {
            return Self::Unknown;
        }
        let own = code.local_code();
        let mut rows = LOSSES.iter();
        let row = rows.find(|(_, kind, codes)| {
            *kind == code.taxonomy() && codes.split(' ').any(|code| code == own)
        });
        let loss = row.map_or(Self::Unknown, |row| row.0);
        let is_serious = !matches!(severity, Severity::Info | Severity::Warning);
        let is_known = severity == Severity::Error && SERIOUS_NOTICES.contains(&own);
        if loss == Self::Notice && is_serious && !is_known {
            return Self::Unknown;
        }
        loss
    }
}

/// The namespace of the codes in [`LOSSES`]
const F3D_LOSSES: &str = "f3d";

/// Some tables of operations stay unread, which can state where an occurrence stands
const UNREAD_POSES: &str = "assembly.operation-table-pose-native";

/// Whether tables of operations stay unread only because they belong to no occurrence. Every design
/// with joints has such tables
///
/// The decoder has one code with one kind and severity for this and for a table that disagrees with
/// the place that it chose. It gives no count, entity or source either, so only its words tell these
/// apart. This is the one loss that is read by its words, and any other wording stops the import
fn is_table_without_occurrence(loss: &LossNote) -> bool {
    const WORDS: &str = "operation table(s) have no unique admitted direct occurrence frame; \
                         they stay native";
    let own = match loss.message.strip_prefix("xref ") {
        // the name of a linked design comes first, which can contain anything
        Some(linked) => linked.rsplit_once(": ").map(|(_, own)| own),
        None => Some(loss.message.as_str()),
    };
    let count = own.and_then(|own| own.strip_suffix(WORDS)?.strip_suffix(' '));
    loss.severity == Severity::Info
        && count.is_some_and(|own| own.parse::<usize>().is_ok_and(|count| count > 0))
}

/// Some records of a solid stay unread. The code does not say which ones
const UNREAD_RECORDS: &str = "geometry.solved-record-untyped";

/// Whether the records that stay unread can only be those that made a spline, because the shape of
/// every face and edge is there
fn has_all_shapes(ir: &cadmpeg_ir::CadIr) -> bool {
    use cadmpeg_ir::geometry::{SolvedCurveGeometry, SolvedSurfaceGeometry};
    let surfaces = ir.geometry.surfaces.iter().map(|own| own.geometry.solved());
    let mut curves = ir.geometry.curves.iter().map(|own| own.geometry.solved());
    let mut has_spline = false;
    for surface in surfaces {
        match surface {
            None | Some(SolvedSurfaceGeometry::Unknown { .. }) => return false,
            Some(SolvedSurfaceGeometry::Nurbs(_)) => has_spline = true,
            Some(_) => {}
        }
    }
    has_spline && curves.all(|own| !matches!(own, None | Some(SolvedCurveGeometry::Unknown { .. })))
}

pub(super) fn tolerance() -> feruscad_kernel::Tolerance {
    feruscad_kernel::Tolerance::new(0.001, 3.).expect("fixed Fusion tolerance")
}

pub(super) fn open(
    name: &str,
    bytes: &[u8],
    format: Format,
    expanded_bytes: usize,
) -> Result<(Inventory, Model), ExchangeError> {
    let mut inv = Inventory::new(name, format, Some(10.));
    inv.transfers.push(
        Transfer::imported(
            "document",
            "appearance",
            Outcome::Unsupported,
            "fusion_appearance_omitted",
        )
        .detail("Fusion display colors and materials omitted"),
    );
    for property in [
        "timeline",
        "sketches",
        "constraints",
        "parameters",
        "joints",
    ] {
        inv.transfers.push(
            Transfer::imported(
                "document",
                property,
                Outcome::Unsupported,
                "fusion_history_omitted",
            )
            .detail(format!("Fusion {property} omitted")),
        );
    }
    inv.transfers.push(
        Transfer::imported(
            "document",
            "units",
            Outcome::Translated,
            "physical_scale_to_mm",
        )
        .detail("Fusion stores lengths in cm. The decoded geometry uses mm."),
    );
    match inspect(bytes, archive::Limits::unpacked(expanded_bytes), &mut inv) {
        Ok(model) => Ok((inv, Model::Fusion(Box::new(model)))),
        Err(error) => Err(ExchangeError::InvalidSource {
            reason: if error.is::<archive::ExpansionLimit>()
                || matches!(
                    error.downcast_ref::<crate::Refusal>(),
                    Some(crate::Refusal::LimitExceeded)
                )
                || error.chain().any(|cause| {
                    cause
                        .downcast_ref::<cadmpeg_core::CodecError>()
                        .is_some_and(|e| matches!(e, cadmpeg_core::CodecError::ResourceLimit(_)))
                }) {
                crate::Refusal::LimitExceeded
            } else {
                crate::Refusal::InvalidInput {
                    message: format!("Fusion archive: {error:#}"),
                }
            },
            inventory: Box::new(inv),
        }),
    }
}

fn inspect(bytes: &[u8], limits: archive::Limits, inv: &mut Inventory) -> Result<ExactAssembly> {
    let archive::Structural { data, meshes } = archive::structural(bytes, limits)?;
    for mesh in &meshes {
        omit_mesh(inv, mesh, "Fusion .paramesh container omitted");
    }
    let decoded = F3dCodec
        .decode(
            &mut Cursor::new(data),
            &limits.options(),
        )
        .map_err(|error| {
            if meshes.is_empty() {
                eyre::Report::new(error)
            } else {
                eyre::eyre!("Unsupported .paramesh bodies omitted. Cannot decode the remaining Fusion data: {error}")
            }
        })?;
    let ir = decoded.ir();
    let rolled_back = history::inspect(ir, inv)?;
    let assembly = assembly::Assembly::resolve(ir)?;
    for unresolved in &assembly.unresolved {
        inv.occurrences.unknown += 1;
        inv.transfers.push(
            Transfer::imported(
                &serde_json::to_string(&unresolved.path)?,
                "occurrence",
                Outcome::Missing,
                "unresolved_path",
            )
            .detail(serde_json::to_string(&unresolved.cause)?),
        );
    }
    let mut refused = Vec::new();
    let mut missing_member = false;
    for loss in &decoded.report().losses {
        let code = loss.code.local_code();
        let is_ours = loss.code.namespace() == F3D_LOSSES;
        if is_ours && code == "mesh.container-missing" && !meshes.is_empty() {
            continue;
        }
        inv.transfers.push(
            Transfer::imported("document", "decoder", Outcome::Unsupported, "fusion_loss")
                .detail(format!("{code}: {}", loss.message)),
        );
        if is_ours
            && (code == UNREAD_RECORDS && has_all_shapes(ir)
                || code == UNREAD_POSES && is_table_without_occurrence(loss))
        {
            continue;
        }
        match Loss::of(&loss.code, loss.severity) {
            Loss::MissingBody => inv.definitions.unknown += 1,
            Loss::MissingMember => missing_member = true,
            Loss::Unknown => inv.occurrences.unknown += 1,
            Loss::Notice => continue,
        }
        refused.push(format!("{code}: {}", loss.message));
    }
    // member and document diagnostics can both describe the same missing path
    if missing_member
        && !assembly
            .unresolved
            .iter()
            .any(|u| matches!(u.cause, assembly::Missing::ExternalOrCloudOnly(_)))
    {
        inv.occurrences.unknown += 1;
    }
    ensure!(
        assembly.unresolved.is_empty(),
        "missing external member or placement: {}",
        serde_json::to_string(&assembly.unresolved)?
    );
    if !refused.is_empty() {
        eyre::bail!(
            "unsupported or incomplete Fusion data: {}",
            refused.join(", ")
        );
    }
    for note in &decoded.report().notes {
        inv.transfers.push(
            Transfer::imported("document", "decoder", Outcome::Translated, "fusion_note")
                .detail(note),
        );
    }
    active(ir, assembly, rolled_back, inv)
}

fn active(
    ir: &cadmpeg_ir::CadIr,
    assembly: assembly::Assembly,
    rolled_back: usize,
    inv: &mut Inventory,
) -> Result<ExactAssembly> {
    for mesh in &ir.model.tessellations {
        omit_inline(inv, mesh);
    }
    if rolled_back > 0 {
        inv.transfers.push(
            Transfer::imported(
                "document",
                "timeline",
                Outcome::Unsupported,
                "rolled_back_steps",
            )
            .detail(format!("{rolled_back} rolled-back timeline steps")),
        );
    }
    for (path, reason) in assembly.excluded {
        inv.transfers.push(
            Transfer::imported(
                &serde_json::to_string(&path)?,
                "occurrence",
                Outcome::Unsupported,
                "inactive_occurrence",
            )
            .detail(reason),
        );
    }
    ensure!(
        !assembly.instances.is_empty()
            || !inv
                .transfers
                .iter()
                .any(|t| t.reason == "fusion_mesh_omitted"),
        "Fusion mesh bodies are unsupported. No active solid"
    );
    ensure!(
        !assembly.instances.is_empty(),
        "no active solid ({rolled_back} rolled-back timeline steps)"
    );
    let bodies = &ir.geometry.bodies;
    let by_id: HashMap<_, _> = bodies.iter().map(|b| (&b.id, b)).collect();
    ensure!(by_id.len() == bodies.len(), "duplicate body ID");
    let mut groups = Vec::new();
    let mut indices = HashMap::new();
    for instance in assembly.instances {
        let index = *indices.entry(instance.body.clone()).or_insert_with(|| {
            groups.push((instance.body, Vec::new()));
            groups.len() - 1
        });
        groups[index]
            .1
            .push(geometry::placement(instance.world.affine_rows())?);
    }
    for body in bodies.iter().filter(|b| !indices.contains_key(&b.id)) {
        inv.transfers.push(
            Transfer::imported(
                body.id.as_str(),
                "body",
                Outcome::Unsupported,
                "inactive_definition",
            )
            .detail(format!("Inactive {:?} body omitted", body.kind)),
        );
    }
    let index = ModelIndex::new_model_only(ir);
    let mut labels = HashMap::new();
    for definition in &ir.model.product_definitions {
        if let Some(label) = definition
            .label
            .as_ref()
            .or(definition.source_name.as_ref())
        {
            for key in &definition.bodies {
                labels.insert(key, label);
            }
        }
    }
    let mut model = ExactAssembly::new()?;
    for (i, (key, places)) in groups.into_iter().enumerate() {
        let body = by_id.get(&key).ok_or_eyre("unknown body")?;
        let id = format!("body-{}", i + 1);
        let name = body
            .name
            .as_ref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| labels.get(&key).copied().filter(|s| !s.trim().is_empty()))
            .cloned()
            .unwrap_or_else(|| id.clone());
        let occurrences = (1..=places.len()).map(|n| format!("{id}.{n}")).collect();
        let build = || {
            match body.kind {
                BodyKind::Solid => ensure!(body.unstated.is_none(), "incomplete solid"),
                BodyKind::Wire => eyre::bail!("loose edges or vertices without solid faces"),
                BodyKind::Sheet => eyre::bail!("open sheet without a closed volume"),
                BodyKind::General => eyre::bail!("mixed-dimensional body"),
            }
            geometry::build(&ir.geometry, &index, &key, tolerance())
        };
        let exact = match build() {
            Ok(exact) => exact,
            Err(error) => {
                let reason = format!("{name}: {error:#}");
                inv.definitions.incomplete += 1;
                inv.occurrences.incomplete += places.len();
                inv.transfers.push(
                    Transfer::imported(&id, "body", Outcome::Unsupported, "unavailable_body")
                        .detail(&reason),
                );
                inv.items.push(Item {
                    id,
                    name,
                    occurrences,
                    missing: Some(reason),
                });
                continue;
            }
        };
        inv.transfers.push(
            Transfer::imported(&id, "boundary", Outcome::Translated, "fusion_solid").detail(
                format!(
                    "{} faces, {} edges, {} cone tips",
                    exact.boundary().faces.len(),
                    exact.boundary().edges.len(),
                    exact.point_loops().len()
                ),
            ),
        );
        inv.definitions.known += 1;
        inv.occurrences.known += places.len();
        model = model.with_body(&id, exact, places)?;
        inv.items.push(Item {
            id,
            name,
            occurrences,
            missing: None,
        });
    }
    ensure!(
        inv.definitions.known != 0,
        "no supported active solid. {}",
        inv.items
            .iter()
            .filter_map(|i| i.missing.as_deref())
            .next()
            .unwrap_or_default()
    );
    Ok(model)
}

fn omit_mesh(inv: &mut Inventory, id: &str, reason: &str) {
    inv.transfers.push(
        Transfer::imported(id, "mesh", Outcome::Unsupported, "fusion_mesh_omitted").detail(reason),
    );
}

fn omit_inline(inv: &mut Inventory, mesh: &Tessellation) {
    omit_mesh(
        inv,
        mesh.id.as_str(),
        &format!(
            "Inline Fusion mesh omitted ({} triangles)",
            mesh.triangle_count()
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::{Format, Inventory, LOSSES, Loss, active, assembly};
    use cadmpeg_ir::{
        examples::unit_cube,
        geometry::{
            SolvedSurfaceGeometry, SurfaceGeometry,
            nurbs::{NurbsPoleGrid, NurbsSurface, NurbsSurfaceAxis},
        },
        math::Point3,
        report::{
            Severity,
            loss::{LossKind, LossNote, LossTaxonomy},
        },
        tessellation::{Tessellation, TessellationMesh},
        topology::BodyKind,
    };

    #[test]
    fn inline_mesh_is_reported_even_when_a_solid_survives() {
        let mut ir = unit_cube().unwrap();
        ir.model.tessellations.push(
            Tessellation::new(
                "synthetic:cube:tessellation#1".try_into().unwrap(),
                TessellationMesh::List {
                    vertices: vec![
                        Point3::new(0., 0., 0.),
                        Point3::new(1., 0., 0.),
                        Point3::new(0., 1., 0.),
                    ],
                    triangles: vec![[0, 1, 2]],
                },
                vec![],
            )
            .unwrap(),
        );
        let mut inv = Inventory::new("mixed", Format::F3d, Some(10.));
        let assembly = assembly::Assembly::resolve(&ir).unwrap();
        let model = active(&ir, assembly, 0, &mut inv).unwrap();
        assert!(model.definition("body-1").is_some());
        assert!(inv.transfers.iter().any(
            |t| t.item == "synthetic:cube:tessellation#1" && t.reason == "fusion_mesh_omitted"
        ));
        let mut inv = Inventory::new("mesh", Format::F3d, Some(10.));
        assert!(
            active(&ir, assembly::Assembly::default(), 0, &mut inv)
                .unwrap_err()
                .to_string()
                .contains("mesh bodies")
        );
    }

    #[test]
    fn a_step_plan_counts_a_shared_solid_once_against_the_encoded_limit() {
        use crate::{
            Limits, Model, Policy, Refusal, Selection, Session, Target, supported_formats,
        };
        let ir = unit_cube().unwrap();
        let session = |encoded_triangles| {
            let mut inventory = Inventory::new("cube", Format::F3d, Some(10.));
            let assembly = assembly::Assembly::resolve(&ir).unwrap();
            let model = active(&ir, assembly, 0, &mut inventory).unwrap();
            inventory.targets = supported_formats()
                .iter()
                .find(|c| c.source == Format::F3d)
                .unwrap()
                .targets;
            Session {
                inventory,
                model: Model::Fusion(Box::new(model)),
                limits: Limits {
                    encoded_triangles,
                    ..Limits::default()
                },
            }
        };
        for (limit, admitted) in [(12, true), (11, false)] {
            let session = session(limit);
            let selected = session.select(Selection::Whole).unwrap();
            let plan = session.plan(selected, Target::Step, Policy::Standard);
            match plan {
                Ok(_) => assert!(admitted),
                Err(error) => assert_eq!((error, admitted), (Refusal::LimitExceeded, false)),
            }
        }
    }

    #[test]
    fn loose_wires_do_not_change_the_next_solids_selection_id() {
        let mut ir = unit_cube().unwrap();
        let mut wire = ir.geometry.bodies[0].clone();
        wire.id = "synthetic:cube:body#2".try_into().unwrap();
        wire.kind = BodyKind::Wire;
        ir.model.product_definitions[0]
            .bodies
            .insert(0, wire.id.clone());
        ir.geometry.bodies.push(wire);
        let mut inv = Inventory::new("mixed", Format::F3d, Some(10.));
        let assembly = assembly::Assembly::resolve(&ir).unwrap();
        let model = active(&ir, assembly, 0, &mut inv).unwrap();
        assert!(model.definition("body-1").is_none());
        assert!(
            inv.items[0]
                .missing
                .as_ref()
                .unwrap()
                .contains("loose edges")
        );
        assert_eq!(
            model.definition("body-2").unwrap().0.boundary().faces.len(),
            6
        );
        assert_eq!(inv.definitions.incomplete, 1);
    }

    #[test]
    fn a_rollback_with_no_active_instances_refuses_the_saved_cube() {
        let ir = unit_cube().unwrap();
        let mut inv = Inventory::new("rolled", Format::F3d, Some(10.));
        let error = active(&ir, assembly::Assembly::default(), 2, &mut inv).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("no active solid (2 rolled-back timeline steps)")
        );
        assert_eq!(inv.transfers[0].reason, "rolled_back_steps");
    }

    fn kind(code: &'static str, taxonomy: LossTaxonomy) -> LossKind {
        LossKind::namespaced(cadmpeg_ir::loss_namespace!("f3d"), code, taxonomy)
    }

    fn of(code: &'static str) -> Loss {
        let row = LOSSES
            .iter()
            .find(|row| row.2.split(' ').any(|own| own == code));
        let taxonomy = row.map_or(LossTaxonomy::FeatureHistoryRetained, |row| row.1);
        Loss::of(&kind(code, taxonomy), Severity::Warning)
    }

    #[test]
    fn each_loss_has_one_row() {
        let codes = LOSSES.iter().flat_map(|row| row.2.split(' '));
        let mut seen = std::collections::HashSet::new();
        for code in codes {
            assert!(
                !code.is_empty() && seen.insert(code),
                "{code:?} is there twice"
            );
        }
        assert!(seen.contains(super::SERIOUS_NOTICES[0]));
        assert!(!seen.contains(super::UNREAD_POSES) && !seen.contains(super::UNREAD_RECORDS));
    }

    #[test]
    fn resolved_poses_are_distinct_from_dropped_occurrences() {
        for code in [
            "xref.placement-current-pose",
            "xref.placement-superseded",
            "assembly.occurrence-visibility-native",
            "xref.contained-pose",
            "xref.owned-pose",
            "feature.thread-detail-native",
            "feature.profile-region-hole-inferred",
            "appearance.body-opacity-native",
            "design.sketch-derivation-source-assumed",
            "work-plane.offset-parent-unread",
            "geometry.nurbs-surface-carrier",
        ] {
            assert_eq!(of(code), Loss::Notice, "{code}");
        }
        for code in [
            "assembly.local-occurrence-unplaced",
            "assembly.local-occurrence-current-pose-ambiguous",
            "assembly.local-occurrence-path-pose-disagrees",
            "assembly.local-occurrence-path-pose-unresolved",
            "assembly.operation-table-pose-disagrees",
            "assembly.operation-table-pose-native",
            "geometry.solved-record-untyped",
            "geometry.unknown-surface",
            "topology.unknown-shell",
            "design.unknown-reference",
            "mesh.unknown-error",
            "unknown.diagnostic",
            "assembly.component-insert-order-unknown",
            "xref.placement-identity-assumed",
        ] {
            assert_eq!(of(code), Loss::Unknown, "{code}");
        }
        for code in [
            "xref.member-missing",
            "xref.member-undecoded",
            "assembly.components-external",
        ] {
            assert_eq!(of(code), Loss::MissingMember, "{code}");
        }
        assert_eq!(of("geometry.brep-blob-undecoded"), Loss::MissingBody);
    }

    #[test]
    fn a_new_or_serious_loss_of_the_history_stops_the_import() {
        // a later decoder may add these under a prefix that was fine as a whole before
        for code in [
            "feature.body-dropped",
            "history.future-step-omitted",
            "sketch.unhandled-constraint",
            "feature.recipe-search-budget-exceeded",
            "history.record-framing-failed",
            "history.rollback-unread",
        ] {
            assert_eq!(of(code), Loss::Unknown, "{code}");
        }
        let known = "feature.thread-detail-native";
        let own = kind(known, LossTaxonomy::FeatureHistoryRetained);
        assert_eq!(Loss::of(&own, Severity::Warning), Loss::Notice);
        for severity in [Severity::Error, Severity::Blocking] {
            assert_eq!(Loss::of(&own, severity), Loss::Unknown);
        }
        // the code now stands for something else, or belongs to another decoder
        let other = kind(known, LossTaxonomy::GeometryNotTransferred);
        assert_eq!(Loss::of(&other, Severity::Warning), Loss::Unknown);
        let shared = LossKind::shared(LossTaxonomy::FeatureHistoryRetained);
        assert_eq!(Loss::of(&shared, Severity::Warning), Loss::Unknown);
        let mesh = kind(
            "design.mesh-only-untransferred",
            LossTaxonomy::GeometryNotTransferred,
        );
        assert_eq!(Loss::of(&mesh, Severity::Error), Loss::Notice);
        assert_eq!(Loss::of(&mesh, Severity::Blocking), Loss::Unknown);
    }

    #[test]
    fn unread_records_need_the_shape_of_every_face() {
        let mut ir = unit_cube().unwrap();
        // nothing here can have been made by an unread record
        assert!(!super::has_all_shapes(&ir));
        let at = |x, y| Point3::new(x, y, 0.);
        let axis = || NurbsSurfaceAxis::new(1, vec![0., 0., 1., 1.], false);
        let nurbs = NurbsSurface::new(
            axis(),
            axis(),
            NurbsPoleGrid::Polynomial {
                rows: vec![vec![at(0., 0.), at(0., 1.)], vec![at(1., 0.), at(1., 1.)]],
            },
            false,
        );
        let solved = SolvedSurfaceGeometry::Nurbs(nurbs.unwrap());
        ir.geometry.surfaces[0].geometry = SurfaceGeometry::Solved(solved);
        assert!(super::has_all_shapes(&ir));
        let unknown = SolvedSurfaceGeometry::Unknown { record: None };
        ir.geometry.surfaces[1].geometry = SurfaceGeometry::Solved(unknown);
        assert!(!super::has_all_shapes(&ir));
    }

    #[test]
    fn a_table_that_disagrees_with_a_place_stops_the_import() {
        let is_fine = |severity, message: &str| {
            let code = kind(super::UNREAD_POSES, LossTaxonomy::MetadataNotTransferred);
            let mut loss = LossNote::new(code, message);
            loss.severity = severity;
            super::is_table_without_occurrence(&loss)
        };
        let known = "2 operation table(s) have no unique admitted direct occurrence frame; \
                     they stay native";
        assert!(is_fine(Severity::Info, known));
        assert!(is_fine(Severity::Info, &format!("xref a: b.f3d: {known}")));
        assert!(!is_fine(Severity::Warning, known));
        for other in [
            known.replace('2', "some"),
            known.replace('2', "0"),
            format!("{known}, but one does not"),
            format!("occurrence 1: {known}"),
            "occurrence 1: the component-path record of its containing chain states another pose \
             than its operation table and takes precedence"
                .into(),
        ] {
            assert!(!is_fine(Severity::Info, &other), "{other}");
        }
    }
}
