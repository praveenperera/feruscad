//! Archive forms use the same formula, sketch and tool limits as classic features.
use super::*;
use advanced::{FilterText, local_sketch};
use feruscad_files::parametric::{MAX_SURFACE_DEPTH, Wave2EBody};
use feruscad_kernel::LatticeSurface;
use freeform_topo::PlannedSampling;
use shapes::{point, point_text};
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RecipeText {
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<Name>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    additional: Vec<(Name, BodyRecipe)>,
    name: Name,
    source: Source,
    edits: Vec<(Name, Edit)>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BodyRecipe {
    name: Name,
    source: Source,
    edits: Vec<(Name, Edit)>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Source {
    Surface(Box<surfaces::SolidText>),
    Joinery(Box<joinery::JoineryText>),
    Freeform(Box<freeform_topo::BodyText>),
    Polyhedron {
        points: Vec<[FormulaText; 3]>,
        faces: Vec<Vec<usize>>,
    },
    PointHull {
        points: Vec<[FormulaText; 3]>,
    },
    Relief {
        heights: Vec<Vec<FormulaText>>,
        width: Option<FormulaText>,
        depth: Option<FormulaText>,
        scale_z: FormulaText,
        base: FormulaText,
    },
    VoxelJoin {
        left: OperandText,
        right: OperandText,
        sampling: SamplingText,
    },
    VoxelCut {
        base: OperandText,
        tool: OperandText,
        sampling: SamplingText,
    },
    VoxelCommon {
        left: OperandText,
        right: OperandText,
        sampling: SamplingText,
    },
    Lattice {
        base: OperandText,
        kind: LatticeText,
        period: FormulaText,
        wall: FormulaText,
        sampling: SamplingText,
    },
    Infill {
        base: OperandText,
        kind: LatticeText,
        period: FormulaText,
        lattice_wall: FormulaText,
        shell_wall: FormulaText,
        sampling: SamplingText,
    },
    Stock {
        operand: OperandText,
    },
    RoundedPipe {
        points: Vec<[FormulaText; 3]>,
        bend: FormulaText,
        profile: SketchText,
    },
    ExtrudeTo {
        on: PlaneText,
        sketch: SketchText,
        target: OperandText,
        into: FormulaText,
    },
    Minkowski {
        left: OperandText,
        right: OperandText,
    },
    Bar {
        from: [FormulaText; 3],
        to: [FormulaText; 3],
        radius: FormulaText,
    },
    Frame {
        points: Vec<[FormulaText; 3]>,
        bars: Vec<(usize, usize)>,
        radius: FormulaText,
    },
    Roof {
        sketch: SketchText,
        angle: FormulaText,
    },
    GearDrive {
        teeth: FormulaText,
        rack: FormulaText,
        module: FormulaText,
        thickness: FormulaText,
        backlash: FormulaText,
    },
    StepDrive {
        steps: FormulaText,
        distance: FormulaText,
        pin: FormulaText,
    },
    PlanetaryGears {
        sun: FormulaText,
        planet: FormulaText,
        planets: FormulaText,
        module: FormulaText,
        thickness: FormulaText,
        backlash: FormulaText,
    },
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Edit {
<<<<<<< HEAD
    Detail(Box<surface_detail::DetailText>),
||||||| 746bd1126
=======
    Freeform(Box<freeform_topo::EditText>),
>>>>>>> e3d7c33db
    AnyShell {
        open: Vec<FaceText>,
        thickness: FormulaText,
        cell: Option<FormulaText>,
    },
    AnyHollow {
        thickness: FormulaText,
        cell: Option<FormulaText>,
    },
    AnyShellAround {
        open: Vec<FaceText>,
        thickness: FormulaText,
        cell: Option<FormulaText>,
    },
    AnyOffset {
        distance: FormulaText,
        cell: Option<FormulaText>,
    },
    VoxelOffset {
        distance: FormulaText,
        sampling: SamplingText,
    },
    VoxelShell {
        wall: FormulaText,
        sampling: SamplingText,
    },
    Simplify {},
    FewerTriangles {
        within: FormulaText,
        sharp: FormulaText,
    },
    ReliefCut {
        on: SupportText,
        heights: Vec<Vec<FormulaText>>,
        width: Option<FormulaText>,
        depth: Option<FormulaText>,
        scale_z: FormulaText,
        base: FormulaText,
    },
    Split {
        plane: PlaneText,
        positive: bool,
    },
    FilletEach {
        rounds: Vec<(Vec<FilterText>, FormulaText)>,
    },
    VaryingFillet {
        filter: Vec<FilterText>,
        stops: Vec<(FormulaText, FormulaText)>,
    },
    UnevenChamfer {
        filter: Vec<FilterText>,
        reference: FaceText,
        on: FormulaText,
        across: FormulaText,
    },
    RemoveFaces {
        faces: Vec<FaceText>,
    },
    Raised {
        text: String,
        font: Vec<u8>,
        height: FormulaText,
        depth: FormulaText,
        plane: PlaneText,
    },
    Engraved {
        text: String,
        font: Vec<u8>,
        height: FormulaText,
        depth: FormulaText,
        plane: PlaneText,
    },
    Pierced {
        text: String,
        font: Vec<u8>,
        height: FormulaText,
        plane: PlaneText,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum SamplingText {
    Cell {
        size: FormulaText,
        padding: Option<FormulaText>,
    },
    Across {
        cells: FormulaText,
        padding: Option<FormulaText>,
    },
}

macro_rules! sampling_text {
    ($s:expr) => {
        if let Some((size, padding)) = $s.as_cell() {
            SamplingText::Cell {
                size: FormulaText::of(size)?,
                padding: padding.as_ref().map(FormulaText::of).transpose()?,
            }
        } else if let Some((cells, padding)) = $s.as_across() {
            SamplingText::Across {
                cells: FormulaText::of(cells)?,
                padding: padding.as_ref().map(FormulaText::of).transpose()?,
            }
        } else {
            return Err(NotPortable::Text("unknown sampling".into()));
        }
    };
}

impl SamplingText {
    pub(super) fn of(sampling: &PlannedSampling) -> Written<Self> {
        Ok(sampling_text!(sampling))
    }
    pub(super) fn sampling(self) -> Read<PlannedSampling> {
        Ok(match self {
            Self::Cell { size, padding } => PlannedPart::sampling_cell(
                size.formula()?,
                padding.as_ref().map(FormulaText::formula).transpose()?,
            ),
            Self::Across { cells, padding } => PlannedPart::sampling_across(
                cells.formula()?,
                padding.as_ref().map(FormulaText::formula).transpose()?,
            ),
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum LatticeText {
    Gyroid,
    SchwarzP,
    Diamond,
}
impl From<LatticeSurface> for LatticeText {
    fn from(surface: LatticeSurface) -> Self {
        match surface {
            LatticeSurface::Gyroid => Self::Gyroid,
            LatticeSurface::SchwarzP => Self::SchwarzP,
            LatticeSurface::Diamond => Self::Diamond,
        }
    }
}
impl From<LatticeText> for LatticeSurface {
    fn from(surface: LatticeText) -> Self {
        match surface {
            LatticeText::Gyroid => Self::Gyroid,
            LatticeText::SchwarzP => Self::SchwarzP,
            LatticeText::Diamond => Self::Diamond,
        }
    }
}

impl RecipeText {
    /// The imported solid of each body. The first body has no name when it has that of the part
    pub(super) fn solids(&self) -> impl Iterator<Item = (Option<&Key>, &SolidText)> {
        let first = (self.body.as_ref().map(|name| &name.0), &self.source);
        let others = self.additional.iter();
        let others = others.map(|(name, body)| (Some(&name.0), &body.source));
        let all = std::iter::once(first).chain(others);
        all.filter_map(|(body, source)| match source {
            Source::Freeform(text) => Some((body, text.imported()?)),
            _ => None,
        })
    }

    pub(super) fn of(
        part: &PlannedPart,
        solids: &mut BTreeMap<(Key, Key), SolidText>,
    ) -> Written<Option<Self>> {
        let mut recipes = part.recipes();
        let Some((key, first)) = recipes.next() else {
            return Ok(None);
        };
        let BodyRecipe {
            name,
            source,
            edits,
        } = BodyRecipe::of(
            first,
            solids.remove(&(part.name.clone(), key.clone())),
            MAX_SURFACE_DEPTH,
        )?;
        Ok(Some(Self {
            body: (key != &part.name).then(|| key.into()),
            name,
            source,
            edits,
            additional: each(recipes, |(k, b)| -> Written<_> {
                let solid = solids.remove(&(part.name.clone(), k.clone()));
                Ok((k.into(), BodyRecipe::of(b, solid, MAX_SURFACE_DEPTH)?))
            })?,
        }))
    }
    pub(super) fn part(
        self,
        name: Key,
        solids: &BTreeMap<(Key, Key), Arc<Solid>>,
    ) -> Read<PlannedPart> {
        let solid = |body: &Key| solids.get(&(name.clone(), body.clone()));
        let body = self.body.map_or_else(|| name.clone(), |n| n.0);
        let first = solid(&body);
        let mut bodies = vec![(
            body,
            BodyRecipe {
                name: self.name,
                source: self.source,
                edits: self.edits,
            }
            .decode(first, MAX_SURFACE_DEPTH)?,
        )];
        for (k, b) in self.additional {
            let own = b.decode(solid(&k.0), MAX_SURFACE_DEPTH)?;
            bodies.push((k.0, own));
        }
        Ok(PlannedPart::from_recipes(name, bodies)?)
    }
}
impl BodyRecipe {
    pub(super) fn of(
        body: &Wave2EBody,
        solid: Option<SolidText>,
        remaining: usize,
    ) -> Written<Self> {
        let value = &body.first;
        let source = if let Some((solid,)) = value.as_surface_solid() {
            Source::Surface(Box::new(surfaces::SolidText::of(solid, remaining)?))
        } else if let Some((body,)) = value.as_joinery() {
            Source::Joinery(Box::new(joinery::JoineryText::of(body, MAX_TOOL_DEPTH)?))
        } else if let Some((body,)) = value.as_freeform() {
            Source::Freeform(Box::new(freeform_topo::BodyText::of(body, solid)?))
        } else if let Some((points, faces)) = value.as_polyhedron() {
            Source::Polyhedron {
                points: each(points, point_text)?,
                faces: faces.clone(),
            }
        } else if let Some((points,)) = value.as_point_hull() {
            Source::PointHull {
                points: each(points, point_text)?,
            }
        } else if let Some((heights, width, depth, scale_z, base)) = value.as_relief() {
            Source::Relief {
                heights: each(heights, |row| each(row, FormulaText::of))?,
                width: width.as_ref().map(FormulaText::of).transpose()?,
                depth: depth.as_ref().map(FormulaText::of).transpose()?,
                scale_z: FormulaText::of(scale_z)?,
                base: FormulaText::of(base)?,
            }
        } else if let Some((left, right, sampling)) = value.as_voxel_join() {
            Source::VoxelJoin {
                left: OperandText::of(left, MAX_TOOL_DEPTH)?,
                right: OperandText::of(right, MAX_TOOL_DEPTH)?,
                sampling: sampling_text!(sampling),
            }
        } else if let Some((base, tool, sampling)) = value.as_voxel_cut() {
            Source::VoxelCut {
                base: OperandText::of(base, MAX_TOOL_DEPTH)?,
                tool: OperandText::of(tool, MAX_TOOL_DEPTH)?,
                sampling: sampling_text!(sampling),
            }
        } else if let Some((left, right, sampling)) = value.as_voxel_common() {
            Source::VoxelCommon {
                left: OperandText::of(left, MAX_TOOL_DEPTH)?,
                right: OperandText::of(right, MAX_TOOL_DEPTH)?,
                sampling: sampling_text!(sampling),
            }
        } else if let Some((base, kind, period, wall, sampling)) = value.as_lattice() {
            Source::Lattice {
                base: OperandText::of(base, MAX_TOOL_DEPTH)?,
                kind: (*kind).into(),
                period: FormulaText::of(period)?,
                wall: FormulaText::of(wall)?,
                sampling: sampling_text!(sampling),
            }
        } else if let Some((base, kind, period, lattice_wall, shell_wall, sampling)) =
            value.as_infill()
        {
            Source::Infill {
                base: OperandText::of(base, MAX_TOOL_DEPTH)?,
                kind: (*kind).into(),
                period: FormulaText::of(period)?,
                lattice_wall: FormulaText::of(lattice_wall)?,
                shell_wall: FormulaText::of(shell_wall)?,
                sampling: sampling_text!(sampling),
            }
        } else if let Some((operand,)) = value.as_stock() {
            Source::Stock {
                operand: OperandText::of(operand, MAX_TOOL_DEPTH)?,
            }
        } else if let Some((points, bend, profile)) = value.as_rounded_pipe() {
            Source::RoundedPipe {
                points: each(points, point_text)?,
                bend: FormulaText::of(bend)?,
                profile: SketchText::of(profile)?,
            }
        } else if let Some((on, sketch, target, into)) = value.as_extrude_to() {
            Source::ExtrudeTo {
                on: PlaneText::of(on)?,
                sketch: SketchText::of(sketch)?,
                target: OperandText::of(target, MAX_TOOL_DEPTH)?,
                into: FormulaText::of(into)?,
            }
        } else if let Some((left, right)) = value.as_minkowski() {
            Source::Minkowski {
                left: OperandText::of(left, MAX_TOOL_DEPTH)?,
                right: OperandText::of(right, MAX_TOOL_DEPTH)?,
            }
        } else if let Some((from, to, radius)) = value.as_bar() {
            Source::Bar {
                from: point_text(from)?,
                to: point_text(to)?,
                radius: FormulaText::of(radius)?,
            }
        } else if let Some((points, bars, radius)) = value.as_frame() {
            Source::Frame {
                points: each(points, point_text)?,
                bars: bars.clone(),
                radius: FormulaText::of(radius)?,
            }
        } else if let Some((sketch, angle)) = value.as_roof() {
            Source::Roof {
                sketch: SketchText::of(sketch)?,
                angle: FormulaText::of(angle)?,
            }
        } else if let Some((teeth, rack, module, thickness, backlash)) = value.as_gear_drive() {
            Source::GearDrive {
                teeth: FormulaText::of(teeth)?,
                rack: FormulaText::of(rack)?,
                module: FormulaText::of(module)?,
                thickness: FormulaText::of(thickness)?,
                backlash: FormulaText::of(backlash)?,
            }
        } else if let Some((steps, distance, pin)) = value.as_step_drive() {
            Source::StepDrive {
                steps: FormulaText::of(steps)?,
                distance: FormulaText::of(distance)?,
                pin: FormulaText::of(pin)?,
            }
        } else if let Some((sun, planet, planets, module, thickness, backlash)) =
            value.as_planetary_gears()
        {
            Source::PlanetaryGears {
                sun: FormulaText::of(sun)?,
                planet: FormulaText::of(planet)?,
                planets: FormulaText::of(planets)?,
                module: FormulaText::of(module)?,
                thickness: FormulaText::of(thickness)?,
                backlash: FormulaText::of(backlash)?,
            }
        } else {
            return Err(NotPortable::Text("unknown kernel feature".into()));
        };
        let edits = each(&body.then, |(name, value)| {
            let edit = if let Some((detail,)) = value.as_detail() {
                Edit::Detail(Box::new(surface_detail::DetailText::of(detail, remaining)?))
            } else if let Some((open, thickness, cell)) = value.as_any_shell() {
                Edit::AnyShell {
                    open: each(open, FaceText::of)?,
                    thickness: FormulaText::of(thickness)?,
                    cell: cell.as_ref().map(FormulaText::of).transpose()?,
                }
            } else if let Some((edit,)) = value.as_freeform_step() {
                Edit::Freeform(Box::new(freeform_topo::EditText::of(edit)?))
            } else if let Some((thickness, cell)) = value.as_any_hollow() {
                Edit::AnyHollow {
                    thickness: FormulaText::of(thickness)?,
                    cell: cell.as_ref().map(FormulaText::of).transpose()?,
                }
            } else if let Some((open, thickness, cell)) = value.as_any_shell_around() {
                Edit::AnyShellAround {
                    open: each(open, FaceText::of)?,
                    thickness: FormulaText::of(thickness)?,
                    cell: cell.as_ref().map(FormulaText::of).transpose()?,
                }
            } else if let Some((distance, cell)) = value.as_any_offset() {
                Edit::AnyOffset {
                    distance: FormulaText::of(distance)?,
                    cell: cell.as_ref().map(FormulaText::of).transpose()?,
                }
            } else if let Some((distance, sampling)) = value.as_voxel_offset() {
                Edit::VoxelOffset {
                    distance: FormulaText::of(distance)?,
                    sampling: sampling_text!(sampling),
                }
            } else if let Some((wall, sampling)) = value.as_voxel_shell() {
                Edit::VoxelShell {
                    wall: FormulaText::of(wall)?,
                    sampling: sampling_text!(sampling),
                }
            } else if let Some(()) = value.as_simplify() {
                Edit::Simplify {}
            } else if let Some((within, sharp)) = value.as_fewer_triangles() {
                Edit::FewerTriangles {
                    within: FormulaText::of(within)?,
                    sharp: FormulaText::of(sharp)?,
                }
            } else if let Some((on, heights, width, depth, scale_z, base)) = value.as_relief_cut() {
                Edit::ReliefCut {
                    on: SupportText::of(on)?,
                    heights: each(heights, |row| each(row, FormulaText::of))?,
                    width: width.as_ref().map(FormulaText::of).transpose()?,
                    depth: depth.as_ref().map(FormulaText::of).transpose()?,
                    scale_z: FormulaText::of(scale_z)?,
                    base: FormulaText::of(base)?,
                }
            } else if let Some((plane, positive)) = value.as_split() {
                Edit::Split {
                    plane: PlaneText::of(plane)?,
                    positive: *positive,
                }
            } else if let Some((rounds,)) = value.as_fillet_each() {
                Edit::FilletEach {
                    rounds: each(rounds, |(f, r)| {
                        Ok::<_, NotPortable>((each(f, FilterText::of)?, FormulaText::of(r)?))
                    })?,
                }
            } else if let Some((filter, stops)) = value.as_varying_fillet() {
                Edit::VaryingFillet {
                    filter: each(filter, FilterText::of)?,
                    stops: each(stops, |(s, r)| {
                        Ok::<_, NotPortable>((FormulaText::of(s)?, FormulaText::of(r)?))
                    })?,
                }
            } else if let Some((filter, reference, on, across)) = value.as_uneven_chamfer() {
                Edit::UnevenChamfer {
                    filter: each(filter, FilterText::of)?,
                    reference: FaceText::of(reference)?,
                    on: FormulaText::of(on)?,
                    across: FormulaText::of(across)?,
                }
            } else if let Some((faces,)) = value.as_remove_faces() {
                Edit::RemoveFaces {
                    faces: each(faces, FaceText::of)?,
                }
            } else if let Some((text, font, height, depth, plane)) = value.as_raised() {
                Edit::Raised {
                    text: text.clone(),
                    font: font.clone(),
                    height: FormulaText::of(height)?,
                    depth: FormulaText::of(depth)?,
                    plane: PlaneText::of(plane)?,
                }
            } else if let Some((text, font, height, depth, plane)) = value.as_engraved() {
                Edit::Engraved {
                    text: text.clone(),
                    font: font.clone(),
                    height: FormulaText::of(height)?,
                    depth: FormulaText::of(depth)?,
                    plane: PlaneText::of(plane)?,
                }
            } else if let Some((text, font, height, plane)) = value.as_pierced() {
                Edit::Pierced {
                    text: text.clone(),
                    font: font.clone(),
                    height: FormulaText::of(height)?,
                    plane: PlaneText::of(plane)?,
                }
            } else {
                return Err(NotPortable::Text("unknown kernel feature".into()));
            };
            Ok::<_, NotPortable>((name.into(), edit))
        })?;
        Ok(Self {
            name: (&body.name).into(),
            source,
            edits,
        })
    }
    pub(super) fn decode(
        self,
        solid: Option<&Arc<Solid>>,
        remaining: usize,
    ) -> Read<Wave2EBody> {
        let read_sampling = SamplingText::sampling;
        let value = self.source;
        let source = match value {
            Source::Surface(s) => PlannedPart::surface_solid(Box::new(s.solid(remaining)?)),
            Source::Joinery(text) => PlannedPart::joinery(Box::new(text.body(MAX_TOOL_DEPTH)?)),
            Source::Freeform(text) => PlannedPart::freeform(Box::new(text.body(solid)?)),
            Source::Polyhedron { points, faces } => {
                PlannedPart::polyhedron(each(points, point)?, faces)
            }
            Source::PointHull { points } => PlannedPart::point_hull(each(points, point)?),
            Source::Relief {
                heights,
                width,
                depth,
                scale_z,
                base,
            } => PlannedPart::relief(
                each(heights, |row| each(&row, FormulaText::formula))?,
                width.as_ref().map(FormulaText::formula).transpose()?,
                depth.as_ref().map(FormulaText::formula).transpose()?,
                scale_z.formula()?,
                base.formula()?,
            ),
            Source::VoxelJoin {
                left,
                right,
                sampling,
            } => PlannedPart::voxel_join(
                left.operand(MAX_TOOL_DEPTH)?,
                right.operand(MAX_TOOL_DEPTH)?,
                read_sampling(sampling)?,
            ),
            Source::VoxelCut {
                base,
                tool,
                sampling,
            } => PlannedPart::voxel_cut(
                base.operand(MAX_TOOL_DEPTH)?,
                tool.operand(MAX_TOOL_DEPTH)?,
                read_sampling(sampling)?,
            ),
            Source::VoxelCommon {
                left,
                right,
                sampling,
            } => PlannedPart::voxel_common(
                left.operand(MAX_TOOL_DEPTH)?,
                right.operand(MAX_TOOL_DEPTH)?,
                read_sampling(sampling)?,
            ),
            Source::Lattice {
                base,
                kind,
                period,
                wall,
                sampling,
            } => PlannedPart::lattice(
                base.operand(MAX_TOOL_DEPTH)?,
                kind.into(),
                period.formula()?,
                wall.formula()?,
                read_sampling(sampling)?,
            ),
            Source::Infill {
                base,
                kind,
                period,
                lattice_wall,
                shell_wall,
                sampling,
            } => PlannedPart::infill(
                base.operand(MAX_TOOL_DEPTH)?,
                kind.into(),
                period.formula()?,
                lattice_wall.formula()?,
                shell_wall.formula()?,
                read_sampling(sampling)?,
            ),
            Source::Stock { operand } => PlannedPart::stock(operand.operand(MAX_TOOL_DEPTH)?),
            Source::RoundedPipe {
                points,
                bend,
                profile,
            } => PlannedPart::rounded_pipe(
                each(points, point)?,
                bend.formula()?,
                local_sketch(profile)?,
            ),
            Source::ExtrudeTo {
                on,
                sketch,
                target,
                into,
            } => PlannedPart::extrude_to(
                on.plane(None)?,
                local_sketch(sketch)?,
                target.operand(MAX_TOOL_DEPTH)?,
                into.formula()?,
            ),
            Source::Minkowski { left, right } => PlannedPart::minkowski(
                left.operand(MAX_TOOL_DEPTH)?,
                right.operand(MAX_TOOL_DEPTH)?,
            ),
            Source::Bar { from, to, radius } => {
                PlannedPart::bar(point(from)?, point(to)?, radius.formula()?)
            }
            Source::Frame {
                points,
                bars,
                radius,
            } => PlannedPart::frame(each(points, point)?, bars, radius.formula()?),
            Source::Roof { sketch, angle } => {
                PlannedPart::roof(local_sketch(sketch)?, angle.formula()?)
            }
            Source::GearDrive {
                teeth,
                rack,
                module,
                thickness,
                backlash,
            } => PlannedPart::gear_drive(
                teeth.formula()?,
                rack.formula()?,
                module.formula()?,
                thickness.formula()?,
                backlash.formula()?,
            ),
            Source::StepDrive {
                steps,
                distance,
                pin,
            } => PlannedPart::step_drive(steps.formula()?, distance.formula()?, pin.formula()?),
            Source::PlanetaryGears {
                sun,
                planet,
                planets,
                module,
                thickness,
                backlash,
            } => PlannedPart::planetary_gears(
                sun.formula()?,
                planet.formula()?,
                planets.formula()?,
                module.formula()?,
                thickness.formula()?,
                backlash.formula()?,
            ),
        };
        let edits = each(self.edits, |(name, value)| {
            let edit = match value {
                Edit::Detail(own) => PlannedPart::detail(Box::new(own.detail(remaining)?)),
                Edit::Freeform(text) => PlannedPart::freeform_step(Box::new(text.edit()?)),
                Edit::AnyShell {
                    open,
                    thickness,
                    cell,
                } => PlannedPart::any_shell(
                    open.into_iter().map(|f| f.face()).collect(),
                    thickness.formula()?,
                    cell.as_ref().map(FormulaText::formula).transpose()?,
                ),
                Edit::AnyHollow { thickness, cell } => PlannedPart::any_hollow(
                    thickness.formula()?,
                    cell.as_ref().map(FormulaText::formula).transpose()?,
                ),
                Edit::AnyShellAround {
                    open,
                    thickness,
                    cell,
                } => PlannedPart::any_shell_around(
                    open.into_iter().map(|f| f.face()).collect(),
                    thickness.formula()?,
                    cell.as_ref().map(FormulaText::formula).transpose()?,
                ),
                Edit::AnyOffset { distance, cell } => PlannedPart::any_offset(
                    distance.formula()?,
                    cell.as_ref().map(FormulaText::formula).transpose()?,
                ),
                Edit::VoxelOffset { distance, sampling } => {
                    PlannedPart::voxel_offset(distance.formula()?, read_sampling(sampling)?)
                }
                Edit::VoxelShell { wall, sampling } => {
                    PlannedPart::voxel_shell(wall.formula()?, read_sampling(sampling)?)
                }
                Edit::Simplify {} => PlannedPart::simplify(),
                Edit::FewerTriangles { within, sharp } => {
                    PlannedPart::fewer_triangles(within.formula()?, sharp.formula()?)
                }
                Edit::ReliefCut {
                    on,
                    heights,
                    width,
                    depth,
                    scale_z,
                    base,
                } => PlannedPart::relief_cut(
                    on.support(None)?,
                    each(heights, |row| each(&row, FormulaText::formula))?,
                    width.as_ref().map(FormulaText::formula).transpose()?,
                    depth.as_ref().map(FormulaText::formula).transpose()?,
                    scale_z.formula()?,
                    base.formula()?,
                ),
                Edit::Split { plane, positive } => PlannedPart::split(plane.plane(None)?, positive),
                Edit::FilletEach { rounds } => PlannedPart::fillet_each(each(rounds, |(f, r)| {
                    Ok::<_, ModelReadError>((each(f, FilterText::filter)?, r.formula()?))
                })?),
                Edit::VaryingFillet { filter, stops } => PlannedPart::varying_fillet(
                    each(filter, FilterText::filter)?,
                    each(stops, |(s, r)| {
                        Ok::<_, ModelReadError>((s.formula()?, r.formula()?))
                    })?,
                ),
                Edit::UnevenChamfer {
                    filter,
                    reference,
                    on,
                    across,
                } => PlannedPart::uneven_chamfer(
                    each(filter, FilterText::filter)?,
                    reference.face(),
                    on.formula()?,
                    across.formula()?,
                ),
                Edit::RemoveFaces { faces } => {
                    PlannedPart::remove_faces(faces.into_iter().map(|f| f.face()).collect())
                }
                Edit::Raised {
                    text,
                    font,
                    height,
                    depth,
                    plane,
                } => PlannedPart::raised(
                    text,
                    font,
                    height.formula()?,
                    depth.formula()?,
                    plane.plane(None)?,
                ),
                Edit::Engraved {
                    text,
                    font,
                    height,
                    depth,
                    plane,
                } => PlannedPart::engraved(
                    text,
                    font,
                    height.formula()?,
                    depth.formula()?,
                    plane.plane(None)?,
                ),
                Edit::Pierced {
                    text,
                    font,
                    height,
                    plane,
                } => PlannedPart::pierced(text, font, height.formula()?, plane.plane(None)?),
            };
            Ok::<_, ModelReadError>((name.0, edit))
        })?;
        Ok(Wave2EBody {
            name: self.name.0,
            first: source,
            then: edits,
        })
    }
}
