//! Copies of a part in rows, grids and circles, and a part with its mirror image

use feruscad_kernel::{Affine, CopyCircle, CopyRow};
use feruscad_units::{Angle, Length};

use crate::fault::{Fault, FaultCode, InStep, Result};
use crate::operation::Transform;
use crate::parametric::{Dim, PatternRecipe, RecordedSolid, ScopeTag, ShapeOpRecipe};
use crate::place::{Axis, Direction, Plane};
use crate::solid::Solid;
use feruscad_files::parametric::Boolean;

/// A row whose count and spacing can follow parameters.
#[derive(Clone, Debug)]
pub struct DimRow {
    /// Direction of successive copies.
    pub along: Direction,
    /// Number of copies including the seed.
    pub count: Dim<f64>,
    /// Signed distance between copies.
    pub spacing: Dim<Length>,
}

impl From<Row> for DimRow {
    fn from(row: Row) -> Self {
        Self {
            along: row.along,
            count: (row.count as f64).into(),
            spacing: row.spacing.into(),
        }
    }
}

pub(crate) fn checked_count(count: &Dim<f64>) -> Result<usize> {
    let n = count.value();
    if n.fract() != 0. || n < 1. || n >= usize::MAX as f64 {
        return Err(Fault::new(
            FaultCode::BadCount,
            "copies",
            "expected a positive integer",
        ));
    }
    Ok(n as usize)
}

/// Copies at equal distances along a line
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    /// The way from one copy to the next
    pub along: Direction,
    /// How many there are. The solid itself is the first one and counts
    pub count: usize,
    /// From one copy to the next, so a gap between them is smaller by the size of the solid. Below
    /// zero they go the other way
    pub spacing: Length,
}

impl DimRow {
    fn checked(&self) -> Result<CopyRow> {
        Ok(CopyRow {
            along: self.along.0,
            count: checked_count(&self.count)?,
            spacing: self.spacing.value().in_mm(),
        })
    }
}

impl Solid {
    /// Copies in a row, joined into one solid. A name of the solid is the name of every copy
    ///
    /// ```
    /// use feruscad::{Direction, Point3, Row, Solid, mm};
    ///
    /// let foot = Solid::cylinder(mm(3.0), mm(5.0), Point3::ORIGIN)?;
    /// let feet = foot.in_row(Row { along: Direction::X, count: 4, spacing: mm(20.0) })?;
    /// assert_eq!(feet.surface_count(), 4);
    /// assert!((feet.bounds().size().x - mm(66.0)).abs() < mm(1e-9));
    /// # Ok::<(), feruscad::Fault>(())
    /// ```
    pub fn in_row(&self, row: Row) -> Result<Self> {
        self.in_row_dim(row.into())
    }

    /// Repeat a body with a formula for spacing or count.
    pub fn in_row_dim(&self, row: DimRow) -> Result<Self> {
        let pattern = PatternRecipe::Row(row.clone());
        self.check_pattern(&pattern)?;
        let row = row.checked()?;
        let made = self.0.in_row(row).step(ROW)?;
        Ok(self
            .copied(made, row.places(CopyRow::ALONE), Transform::Row, ROW)
            .with_pattern(self, pattern))
    }

    /// Rows and columns of copies, joined into one solid
    pub fn in_grid(&self, row: Row, column: Row) -> Result<Self> {
        self.in_grid_dim(row.into(), column.into())
    }

    /// Repeat along two rows with independent formulas.
    pub fn in_grid_dim(&self, row: DimRow, column: DimRow) -> Result<Self> {
        let pattern = PatternRecipe::Grid(row.clone(), column.clone());
        self.check_pattern(&pattern)?;
        let (row, column) = (row.checked()?, column.checked()?);
        let made = self.0.in_grid(row, column).step(ROW)?;
        Ok(self
            .copied(made, row.places(column), Transform::Grid, ROW)
            .with_pattern(self, pattern))
    }

    /// Copies at equal angles on a full circle around an axis, joined into one solid. The solid
    /// itself counts
    pub fn in_circle(&self, around: impl Into<Axis>, count: usize) -> Result<Self> {
        self.in_circle_dim(around, count as f64)
    }

    /// Full turn with an editable number of copies.
    pub fn in_circle_dim(
        &self,
        around: impl Into<Axis>,
        count: impl Into<Dim<f64>>,
    ) -> Result<Self> {
        self.around(around.into(), count.into(), None)
    }

    /// Copies from where the solid stands up to an angle around an axis, joined into one solid
    ///
    /// The last one stands at the angle, which is at most a full circle. Below zero they go
    /// clockwise, seen from the tip of the axis. On a full circle the last one would stand on the
    /// first, so there it is like [`in_circle`](Self::in_circle)
    pub fn in_arc(&self, around: impl Into<Axis>, count: usize, angle: Angle) -> Result<Self> {
        self.in_arc_dim(around, count as f64, angle)
    }

    /// An editable sweep, including the last position unless it is a full turn.
    pub fn in_arc_dim(
        &self,
        around: impl Into<Axis>,
        count: impl Into<Dim<f64>>,
        angle: impl Into<Dim<Angle>>,
    ) -> Result<Self> {
        self.around(around.into(), count.into(), Some(angle.into()))
    }

    fn check_pattern(&self, pattern: &PatternRecipe) -> Result<()> {
        ScopeTag::all([self.recipe().tag(), pattern.tag()])
            .unmixed()
            .step("copies")
    }

    fn with_pattern(self, seed: &Self, pattern: PatternRecipe) -> Self {
        self.with_recipe(RecordedSolid::Pattern {
            base: seed.recipe().clone(),
            pattern: Box::new(pattern),
        })
    }

    fn around(&self, axis: Axis, count: Dim<f64>, sweep: Option<Dim<Angle>>) -> Result<Self> {
        let angle = sweep.as_ref().map_or(Angle::degrees(FULL), Dim::value);
        let pattern = PatternRecipe::Circle(axis, count.clone(), sweep);
        self.check_pattern(&pattern)?;
        let count = checked_count(&count)?;
        let circle = CopyCircle {
            axis: axis.into(),
            count,
            degrees: angle.in_degrees(),
        };
        let step = "circle of copies";
        let made = self.0.in_circle(circle).step(step);
        let made = made.map(|made| {
            self.copied(made, circle.places(), Transform::Circle, step)
                .with_pattern(self, pattern)
        });
        made.map_err(|fault| match fault.code {
            FaultCode::BadAngle if circle.degrees.abs() > FULL => {
                fault.measured(angle, Angle::degrees(FULL.copysign(circle.degrees)))
            }
            _ => fault,
        })
    }

    /// The reflected solid alone. Use [`with_mirror`](Self::with_mirror) to keep both halves.
    pub fn mirrored(&self, through: Plane) -> Result<Self> {
        self.reflected(through, ShapeOpRecipe::mirror(through))
    }

    /// Reflect in a plane a signed distance from the origin along its normal.
    pub fn mirrored_dim(&self, normal: Direction, offset: impl Into<Dim<Length>>) -> Result<Self> {
        let offset = offset.into();
        offset.tag().unmixed().step("mirror")?;
        let plane = Plane::facing(normal * offset.value(), normal)?;
        self.reflected(plane, ShapeOpRecipe::Mirror { normal, offset })
    }

    fn reflected(&self, plane: Plane, op: ShapeOpRecipe) -> Result<Self> {
        let by = Affine::mirror(plane.0);
        let made = self.0.moved(by).step("mirror")?;
        Ok(Transform::Mirror
            .on(self, [])
            .with(&by)
            .finish(made)
            .with_shape_op(self, op))
    }

    /// The solid and its mirror image, joined into one. Draw one half of a part and make the whole
    /// of it
    pub fn with_mirror(&self, through: Plane) -> Result<Self> {
        let made = self.0.with_mirror(through.0).step("mirror")?;
        let places = [Affine::IDENTITY, Affine::mirror(through.0)];
        let base = self.recipe().clone();
        let image = RecordedSolid::ShapeOp {
            base: base.clone(),
            op: ShapeOpRecipe::mirror(through),
        };
        Ok(self
            .copied(made, places, Transform::Mirror, "mirror")
            .with_recipe(RecordedSolid::Boolean {
                base,
                op: Boolean::Join,
                tools: vec![image.into()],
            }))
    }
}

/// A full circle in degrees
const FULL: f64 = 360.0;
const ROW: &str = "row of copies";
