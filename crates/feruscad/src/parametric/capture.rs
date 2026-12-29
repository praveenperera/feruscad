use std::num::NonZeroUsize;

use feruscad_files::parametric::{
    FormulaError, IntentKind, ItemId, Key, KeyError, ModelError, Origin, Outcome, ParametricModel,
    SketchPlanError, Transfer,
};

use super::expr::ScopeError;

/// The editable model and any omissions from the SDK construction.
#[derive(Debug)]
pub enum ParametricCapture {
    /// All authored steps and references are present.
    Complete(ParametricModel),
    /// Some authored information could not be represented.
    Partial(PartialParametricCapture),
}

/// A model with at least one reported loss.
#[derive(Debug)]
pub struct PartialParametricCapture {
    model: ParametricModel,
    transfers: Vec<Transfer>,
    losses: NonZeroUsize,
}

impl ParametricCapture {
    pub(super) fn from_model(model: ParametricModel) -> Self {
        let mut transfers = model.transfers();
        let lost = |t: &Transfer| t.origin != Origin::Imported && t.outcome.is_loss();
        transfers.sort_by_key(|t| !lost(t));
        match NonZeroUsize::new(transfers.partition_point(lost)) {
            None => Self::Complete(model),
            Some(losses) => Self::Partial(PartialParametricCapture {
                model,
                transfers,
                losses,
            }),
        }
    }

    /// Take the model only when all authored information survived.
    #[expect(
        clippy::result_large_err,
        reason = "both outcomes return the model by value"
    )]
    pub fn into_complete(self) -> Result<ParametricModel, PartialParametricCapture> {
        match self {
            Self::Complete(model) => Ok(model),
            Self::Partial(partial) => Err(partial),
        }
    }
}

impl PartialParametricCapture {
    /// All losses from authored construction.
    pub fn omissions(&self) -> &[Transfer] {
        &self.transfers[..self.losses.get()]
    }

    /// The full report, including the fixed origin of imported stock.
    pub fn transfers(&self) -> &[Transfer] {
        &self.transfers
    }

    /// Accept the reported losses and take the model.
    pub fn into_partial_model(self) -> ParametricModel {
        self.model
    }
}

/// Why the SDK could not construct a shared model.
#[derive(Debug, thiserror::Error)]
pub enum ParametricError {
    /// A feature name is outside the model's name syntax.
    #[error(transparent)]
    BadKey(#[from] KeyError),
    /// Two distinct names would refer to the same step.
    #[error("feature name collision at {0}")]
    KeyCollision(Key),
    /// Invalid equations.
    #[error(transparent)]
    Formula(#[from] FormulaError),
    /// Invalid sketch references.
    #[error(transparent)]
    Sketch(#[from] SketchPlanError),
    /// The parameters are not those of the scope that belongs to it.
    #[error(transparent)]
    Scope(#[from] ScopeError),
    /// The shared model rejected the plan.
    #[error(transparent)]
    Model(#[from] ModelError),
    /// The operation has no editable representation.
    #[error("cannot capture the solid: {reason}")]
    Unrepresentable {
        /// The operation or reference that could not be retained.
        reason: String,
        /// Losses at the SDK boundary.
        transfers: Vec<Transfer>,
    },
}

impl ParametricError {
    pub(super) fn unsupported(reason: impl Into<String>) -> Self {
        let reason = reason.into();
        Self::Unrepresentable {
            transfers: vec![loss(reason.clone())],
            reason,
        }
    }

    /// Losses recorded before capture stopped.
    pub fn transfers(&self) -> &[Transfer] {
        match self {
            Self::Unrepresentable { transfers, .. } => transfers,
            _ => &[],
        }
    }
}

fn loss(why: String) -> Transfer {
    Transfer {
        of: ItemId::Model,
        what: IntentKind::Features,
        origin: Origin::Authored,
        outcome: Outcome::Unsupported,
        why,
    }
}
