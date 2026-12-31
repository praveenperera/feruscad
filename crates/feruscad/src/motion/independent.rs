//! Parts that never go together, so that no order is missing

use crate::digest::{Digested, Digester};
use crate::fault::{Fault, FaultCode, Result};
use crate::report::Note;
use crate::require::Requirement;

/// Why nobody looks at how the parts of a design go together
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct IndependentParts {
    reason: String,
}

impl IndependentParts {
    fn new(reason: &str) -> Result<Self> {
        let reason = reason.trim();
        if reason.is_empty() {
            let why = "it needs a reason why nobody looks at how the parts go together";
            return Err(Fault::new(FaultCode::BadOptions, "independent parts", why));
        }
        Ok(Self {
            reason: reason.to_owned(),
        })
    }

    pub(crate) fn reason(&self) -> &str {
        &self.reason
    }

    /// Nothing is checked, so the report has the reason without a verdict
    pub(crate) fn note(&self) -> Note {
        let text = format!(
            "nobody looks at how the parts go together, as the model says that they never do: {}",
            self.reason
        );
        Note { part: None, text }
    }
}

impl Digested for IndependentParts {
    fn digest_into(&self, d: &mut Digester) {
        let Self { reason } = self;
        d.text(reason);
    }
}

impl Requirement {
    /// Says that the parts of a design never go together, such as the pieces of a test print or spares on one plate, and puts the
    /// reason into the report
    ///
    /// It takes the place of an [`AssemblyOrder`](crate::AssemblyOrder), so a design has one or the other. All other checks stay
    ///
    /// ```
    /// use feruscad::Requirement;
    ///
    /// Requirement::independent_parts("samples of one test print")?;
    /// assert!(Requirement::independent_parts(" ").is_err());
    /// # Ok::<(), feruscad::Fault>(())
    /// ```
    pub fn independent_parts(reason: &str) -> Result<Self> {
        IndependentParts::new(reason).map(Self::of_independent)
    }
}
