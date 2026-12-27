//! Follows the largest held inscribed disc of a thin stroke up and down across level cuts

use std::cell::OnceCell;
use std::collections::VecDeque;

use feruscad_kernel::{
    Direction, ORIGIN, Plane, Probe, ShapeError, Solid, Table, ThinOrigin, ThinStart, Triangle, V2,
    V3, check_budget, v2, v3,
};

use super::cut::{
    Clearance, Coverage, Seg, Side, Tri, dist_sq, is_floor_disc, near, point_near_tri_2d, pull,
    radius, ray_segment_hit,
};
use super::effort::Effort;
use super::end::{Chain, FreeEnd};
use super::profile::{Disc, End, OPENS, Profile, SLIVER, V_NECK_MAX_WIDTH, Verdict, is_tip};
use super::seen::Seen;
use super::{HALF_LAYER, Piece, ROUNDED, SKIN, TOUCH};

/// A disc is held by its contacts when the shortest convex combination of contact directions has
/// length at most sin(7.5 deg): two sides facing within 15 degrees
const CRITICAL: f64 = 0.130_526_192_220_051_6;

/// A width below which the stroke has vanished to zero in the mesh, in mm
const VANISHES: f64 = 2e-3;

/// Maximum rib reach searched along a stroke before stopping, in mm
const LONGEST_RIB: f64 = 3.0;

/// How far from a height where the body changes it is looked at, in mm
const BESIDE_CORNER: f64 = 0.02;

/// Two sides that share no more height than this, in mm, meet in one corner of the solid. Only
/// rounding makes it more than nothing
const ONE_CORNER: f64 = 1e-6;

/// The faces of a start are looked for up to this many least widths away. No slim section is longer
/// around than twice that
const SEED_REACH: f64 = 8.0;

/// Checked geometric outcome of settling an inscribed disc at `(c, s)`
#[derive(Clone, Copy, Debug)]
enum DiscOutcome {
    /// Verified inside the solid, held by at least two boundary contacts with `pull <= CRITICAL`
    Held { disc: Disc, is_floor: bool },
    /// Proven sufficient width: verified inside the solid with clearance `>= 0.5 * least` to all
    /// boundary segments in a neighborhood covering at least `0.5 * least`
    Wide(V2),
    /// Verified outside the solid at `(c, s)`
    Outside,
    /// Could not prove sufficient width or settle into contact equilibrium (missing segments,
    /// uncovered neighborhood, or non-converged contacts); caller must propagate as `Unknown`
    Unresolved,
}

/// What a place that a wall may go through turned out to be
///
/// A place where no disc settled says nothing about the width, so it is never wide
enum Seat {
    /// Two sides hold a disc that is thinner than the limit
    Held(Disc),
    /// There is room for the least width, or a floor or a roof, which is no wall
    Wide,
    /// The two sides only meet in a corner of the solid, so nothing is between them
    Corner,
    /// No disc could be settled
    Lost,
}

/// Part of a track where a corner opens into the body at both of its ends
struct Excused {
    /// From low to high
    discs: Vec<Disc>,
    /// How far from the end of that corner the body is wide enough
    run: f64,
}

/// What a place says about the walls
pub(super) struct Told {
    pub(super) verdict: Verdict,
    /// Whether it is about the place itself, and not about another height of the same strand
    pub(super) is_here: bool,
}

impl Told {
    fn here(verdict: Verdict) -> Self {
        Self {
            verdict,
            is_here: true,
        }
    }
}

/// What a disc and the track through it turned out to be
struct Judged {
    verdict: Verdict,
    /// The rest of the track, which can be free again farther on
    excused: Vec<Excused>,
}

impl Judged {
    fn alone(verdict: Verdict) -> Self {
        Self {
            verdict,
            excused: Vec::new(),
        }
    }
}

impl From<DiscOutcome> for Seat {
    fn from(outcome: DiscOutcome) -> Self {
        match outcome {
            DiscOutcome::Held {
                disc,
                is_floor: false,
            } => Self::Held(disc),
            DiscOutcome::Held { is_floor: true, .. } | DiscOutcome::Wide(_) => Self::Wide,
            DiscOutcome::Outside | DiscOutcome::Unresolved => Self::Lost,
        }
    }
}

/// Where a ray along the rib first leaves its thin section
enum RibEnd {
    Air(f64),
    Wall(f64),
}

/// How the climb of a disc ends
enum Climb {
    /// Nothing holds it, or the cut does not tell
    Ends(DiscOutcome),
    /// It does not get larger from here
    Stands(V2),
}

/// Result of checking whether a settled disc lies inside an acute 2D boundary corner
#[derive(Clone, Copy, Debug)]
enum CornerResolution {
    /// Outside an excused corner, so track this disc as-is
    Keep(Disc),
    /// Inside a sharp or blunt corner that opens into proven wide material
    Wide {
        first: Disc,
        /// How far from its tip that is, in mm
        run: f64,
    },
    /// Inside a 2D sharp corner that opens at `>= OPENS` into a strictly wider held body disc
    Body(Disc),
}

impl CornerResolution {
    /// The first wide section ends the tip. A neck behind it is a separate stroke
    fn tip(end: V2, run: f64, first: Disc) -> Self {
        if end.distance_to(first.c) > run {
            Self::Keep(first)
        } else {
            Self::Wide { first, run }
        }
    }
}

/// A way up that passes an edge by less than this, in mm2 of the triangle that it makes with the
/// edge, or a face by less than this in mm, can be on either side of it
const ON_EDGE: f64 = 1e-9;

/// How many meshes are kept besides the one in use. A track, the corner walk and the seeds of a
/// start look at a few places in turn
const SPARE_MESHES: usize = 4;

/// The faces of the solid near one place
#[derive(Default)]
struct Mesh {
    coverage: Coverage,
    tris: Vec<Tri>,
}

impl Mesh {
    /// The side that a place at height `s` is on, by the first face straight above it. `at` is the
    /// same place in the solid
    ///
    /// It stays open where that face is not loaded, or where the way up goes along an edge
    fn side_of(&self, c: V2, s: f64, at: V3) -> Side {
        let mut first = (f64::INFINITY, Side::Open);
        for tri in self.tris.iter().filter(|tri| tri.z_hi >= s) {
            let [(a, a_s), (b, b_s), (d, d_s)] = tri.p;
            let parts = [
                (d - b).cross(c - b),
                (a - d).cross(c - d),
                (b - a).cross(c - a),
            ];
            if parts.iter().any(|&x| x > ON_EDGE) && parts.iter().any(|&x| x < -ON_EDGE) {
                continue;
            }
            if parts.iter().any(|x| x.abs() <= ON_EDGE) {
                return Side::Open;
            }
            let whole = parts[0] + parts[1] + parts[2];
            let height = (a_s * parts[0] + b_s * parts[1] + d_s * parts[2]) / whole - s;
            if height.abs() <= ON_EDGE {
                return Side::Open;
            }
            if height > 0.0 && height < first.0 {
                // a face looks away from the material
                let side = if whole > 0.0 {
                    Side::Material
                } else {
                    Side::Air
                };
                first = (height, side);
            }
        }
        if self.coverage.covers(at, first.0) {
            first.1
        } else {
            Side::Open
        }
    }
}

/// A cut at one height, reused while walking away from a corner
#[derive(Default)]
struct LocalCut {
    coverage: Coverage,
    segments: Vec<Seg>,
}

/// Everything that is followed in one piece of a body
///
/// Cuts with one normal share a [`Follow`], so what one of them has judged is known to the others,
/// and to the starts between them
pub(super) struct Tracks<'a> {
    piece: &'a Piece<'a>,
    follows: Vec<Follow<'a>>,
}

impl<'a> Tracks<'a> {
    pub(super) fn of(piece: &'a Piece<'a>) -> Self {
        Self {
            piece,
            follows: Vec::new(),
        }
    }

    /// The tracks along a normal for one least width, which stop at a floor
    pub(super) fn along(
        &mut self,
        normal: Direction,
        least: f64,
        floor: f64,
    ) -> Result<&mut Follow<'a>, ShapeError> {
        let n = normal.vector();
        let found = self
            .follows
            .iter()
            .position(|f| f.n == n && f.least == least && f.floor == floor);
        let at = match found {
            Some(at) => at,
            None => {
                self.follows
                    .push(Follow::new(self.piece, normal, least, floor)?);
                self.follows.len() - 1
            }
        };
        Ok(&mut self.follows[at])
    }
}

/// Tracks held inscribed discs up and down through a solid along one plane normal
pub(super) struct Follow<'a> {
    solid: &'a Solid,
    probe: &'a Probe,
    least: f64,
    /// Tracking stops and marks `End::Lands` when descending to this height (first-layer boundary)
    floor: f64,
    /// Shared by everything that follows discs in this piece
    effort: &'a Effort,
    x: V3,
    y: V3,
    n: V3,
    is_level: bool,
    solid_diag: f64,
    sheet_id: &'a Table<Triangle, u32>,
    mesh: Mesh,
    /// Meshes that were in use before, the latest one last
    spare: Vec<Mesh>,
    /// The mesh for the walk along a corner, which looks much farther
    wide: Mesh,
    segs_buf: Vec<Seg>,
    local_buf: Vec<Seg>,
    seen: Seen,
    /// Excused tracks, with the verdict on the parts of them that no corner excuses
    searched: Seen,
    /// All corners of the solid, from low to high along the normal
    corners: OnceCell<Vec<(V2, f64)>>,
}

/// How far ahead the last disc of a track has the least width, if it goes on as it does now
fn until_wide(discs: &[Disc], least: f64) -> Option<f64> {
    let [.., before, last] = discs else {
        return None;
    };
    let grows = (last.w - before.w) / (last.s - before.s).abs();
    (grows > 0.0).then_some((least - last.w) / grows)
}

/// Groups edge-adjacent coplanar triangles into shared sheet IDs in O(T)
fn coplanar_sheets(solid: &Solid) -> Table<Triangle, u32> {
    let n = solid.triangle_count();
    let mut normals = Vec::with_capacity(n);
    for t in solid.triangles() {
        let nv = solid.normal(t);
        let l = nv.len();
        normals.push(if l > 0.0 {
            nv * (1.0 / l)
        } else {
            v3(0.0, 0.0, 0.0)
        });
    }
    let pair = solid.pair();
    let normals = Table::<Triangle, _>::from(normals);
    let mut sheet = Table::filled(n, u32::MAX);
    let mut queue = VecDeque::new();
    let mut next_id = 0u32;
    for start in solid.triangles() {
        if sheet[start] != u32::MAX {
            continue;
        }
        let id = next_id;
        next_id += 1;
        sheet[start] = id;
        queue.push_back(start);
        while let Some(cur) = queue.pop_front() {
            let cur_n = normals[cur];
            for side in cur.sides() {
                let nb = pair[side].triangle();
                if sheet[nb] == u32::MAX && cur_n.dot(normals[nb]) > 1.0 - 1e-5 {
                    sheet[nb] = id;
                    queue.push_back(nb);
                }
            }
        }
    }
    sheet
}

impl<'a> Follow<'a> {
    fn new(
        piece: &'a Piece<'_>,
        normal: Direction,
        least: f64,
        floor: f64,
    ) -> Result<Self, ShapeError> {
        let solid = piece.solid;
        let plane = Plane::facing(ORIGIN, normal)?;
        let n = normal.vector();
        let bounds = solid.bounds();
        Ok(Self {
            solid,
            probe: piece.probe(),
            least,
            floor,
            effort: &piece.effort,
            x: plane.x().vector(),
            y: plane.y().vector(),
            n,
            is_level: n == Direction::Z.vector(),
            solid_diag: (bounds.high - bounds.low).len(),
            sheet_id: piece.sheets.get_or_init(|| coplanar_sheets(solid)),
            mesh: Mesh::default(),
            spare: Vec::new(),
            wide: Mesh::default(),
            segs_buf: Vec::new(),
            local_buf: Vec::new(),
            seen: Seen::new(least),
            searched: Seen::new(least),
            corners: OnceCell::new(),
        })
    }

    /// The center and the height of a place in the frame of the cuts
    fn in_frame(&self, p: V3) -> (V2, f64) {
        (v2(p.dot(self.x), p.dot(self.y)), p.dot(self.n))
    }

    pub(super) fn place(&self, c: V2, s: f64) -> V3 {
        self.x * c.x + self.y * c.y + self.n * s
    }

    fn inside(&self, c: V2, s: f64) -> bool {
        self.probe.contains(self.place(c, s))
    }

    /// Whether a place in a cut is in the material. The nearest edges tell if the cut has them all,
    /// which takes a hundredth of the time that the whole solid needs so close to its surface
    fn is_material(&self, near: Clearance, coverage: Coverage, c: V2, s: f64) -> bool {
        if near.side == Side::Open || !coverage.covers(self.place(c, s), near.radius) {
            return self.inside(c, s);
        }
        near.side == Side::Material
    }

    /// Same as [`is_material`](Self::is_material) for a cut of the faces that are loaded now
    fn is_material_at(&self, segs: &[Seg], c: V2, s: f64) -> bool {
        self.is_material(Clearance::of(segs, c), self.mesh.coverage, c, s)
    }

    fn max_step(&self) -> f64 {
        0.5 * self.least.clamp(0.5, 2.0)
    }

    /// Whether every face of the solid within distance `radius` of `(c, s)` is guaranteed to be in
    /// `self.mesh.tris`
    fn loaded_covers(&self, c: V2, s: f64, radius: f64) -> bool {
        self.mesh
            .coverage
            .covers(self.place(c, s), radius.min(self.solid_diag + 0.1))
    }

    /// Ensures all faces within `needed_radius` of `(c, s)` (up to the full solid diagonal, never
    /// capped at an arbitrary constant) are loaded into `self.mesh`
    fn load(&mut self, c: V2, s: f64, needed_radius: f64) {
        let p = self.place(c, s);
        let want = needed_radius.min(self.solid_diag + 0.1);
        if self.mesh.coverage.covers(p, want + 1e-3) {
            return;
        }
        let known = self
            .spare
            .iter()
            .rposition(|mesh| mesh.coverage.covers(p, want + 1e-3));
        let mut next = match known {
            Some(at) => self.spare.remove(at),
            None if self.spare.len() < SPARE_MESHES => Mesh::default(),
            // its memory is used again
            None => self.spare.remove(0),
        };
        if known.is_none() {
            self.fill(&mut next, p, want);
        }
        self.spare.push(std::mem::replace(&mut self.mesh, next));
    }

    /// Gets the faces within `want` of a place, and some more so that the next places have theirs
    fn fill(&self, mesh: &mut Mesh, p: V3, want: f64) {
        let max_step = self.max_step();
        let reload = 0.30_f64.max(0.5 * max_step);
        let target = want + max_step + reload + 0.05;
        let bounds = self.solid.bounds();
        let far_corner = (p.x - bounds.low.x)
            .abs()
            .max((bounds.high.x - p.x).abs())
            .max((p.y - bounds.low.y).abs())
            .max((bounds.high.y - p.y).abs())
            .max((p.z - bounds.low.z).abs())
            .max((bounds.high.z - p.z).abs());
        let reach = if target >= far_corner {
            mesh.coverage = Coverage::Whole;
            far_corner + 0.1
        } else {
            mesh.coverage = Coverage::Local {
                at: p,
                reach: target,
            };
            target
        };
        let raw = self.probe.faces_near_indexed(p, reach);
        let pair = self.solid.pair();
        mesh.tris.clear();
        mesh.tris.reserve(raw.len());
        for pf in raw {
            let f = pf.corners;
            let mut proj = [(v2(0.0, 0.0), 0.0); 3];
            let (mut z_lo, mut z_hi) = (f64::INFINITY, f64::NEG_INFINITY);
            for (k, &pt) in f.iter().enumerate() {
                let (at, h) = self.in_frame(pt);
                proj[k] = (at, h);
                z_lo = z_lo.min(h);
                z_hi = z_hi.max(h);
            }
            let fn_vec = (f[1] - f[0]).cross(f[2] - f[0]);
            let fn_len = fn_vec.len();
            let nz = if fn_len > 0.0 {
                fn_vec.dot(self.n) / fn_len
            } else {
                0.0
            };
            let nbr = pf.face.sides().map(|side| pair[side].triangle());
            mesh.tris.push(Tri {
                face: pf.face,
                sheet: self.sheet_id[pf.face],
                p: proj,
                nbr,
                z_lo,
                z_hi,
                nz,
            });
        }
    }

    fn cut_into(&self, s: f64, out: &mut Vec<Seg>) {
        out.clear();
        for tri in &self.mesh.tris {
            if tri.z_hi <= s || tri.z_lo > s {
                continue;
            }
            let q = tri.p;
            let mut falling: Option<(V2, V2, Triangle)> = None;
            let mut rising: Option<(V2, V2, Triangle)> = None;
            for (k, &nbr) in tri.nbr.iter().enumerate() {
                let i = k;
                let j = (k + 1) % 3;
                let di = q[i].1 - s;
                let dj = q[j].1 - s;
                if di > 0.0 && dj <= 0.0 {
                    // edge falls from above `s` to at-or-below `s`
                    let v = (q[i].0 - q[j].0) * (1.0 / (di - dj));
                    falling = Some((q[j].0 + v * -dj, v, nbr));
                } else if di <= 0.0 && dj > 0.0 {
                    // edge rises from at-or-below `s` to above `s`
                    let v = (q[j].0 - q[i].0) * (1.0 / (dj - di));
                    rising = Some((q[i].0 + v * -di, v, nbr));
                }
            }
            if let (Some((a, va, prev_face)), Some((b, vb, next_face))) = (falling, rising) {
                out.push(Seg {
                    face: tri.face,
                    sheet: tri.sheet,
                    prev_face,
                    next_face,
                    a,
                    b,
                    va,
                    vb,
                    nz: tri.nz,
                });
            }
        }
    }

    /// Moves a disc until its contacts hold it (`pull <= CRITICAL` with `>= 2` contacts) or proves
    /// clearance `>= 0.5 * least`; reloads local geometry whenever movement approaches the loaded
    /// radius and returns `DiscOutcome::Unresolved` on missing segments or unverified equilibrium
    fn settle_verified(&mut self, c: V2, s: f64, critical: f64) -> Result<DiscOutcome, ShapeError> {
        check_budget()?;
        if !self.effort.settle() {
            return Ok(DiscOutcome::Unresolved);
        }
        let mut segs = std::mem::take(&mut self.segs_buf);
        let mut local = std::mem::take(&mut self.local_buf);
        let outcome = self.settle_in(c, s, critical, &mut segs, &mut local);
        self.segs_buf = segs;
        self.local_buf = local;
        outcome
    }

    fn settle_in(
        &mut self,
        c: V2,
        s: f64,
        critical: f64,
        segs: &mut Vec<Seg>,
        local: &mut Vec<Seg>,
    ) -> Result<DiscOutcome, ShapeError> {
        let half_least = 0.5 * self.least;
        self.load(c, s, half_least);
        self.cut_into(s, segs);
        if segs.is_empty() {
            return Ok(self.settled_alone(c, s));
        }
        let start = Clearance::of(segs, c);
        if !self.is_material(start, self.mesh.coverage, c, s) {
            return Ok(DiscOutcome::Outside);
        }
        let c = match self.climb((c, start.radius), s, critical, segs, local)? {
            Climb::Ends(outcome) => return Ok(outcome),
            Climb::Stands(c) => c,
        };

        // final geometric verification against a neighborhood guaranteed to cover the final disc
        let mut last = Clearance::of(segs, c);
        let verify_r = last.radius.min(half_least) + 1e-4;
        if !self.loaded_covers(c, s, verify_r) {
            self.load(c, s, verify_r.max(half_least));
            self.cut_into(s, segs);
            last = Clearance::of(segs, c);
        }
        if segs.is_empty() {
            return Ok(self.settled_alone(c, s));
        }
        if !self.is_material(last, self.mesh.coverage, c, s) {
            return Ok(DiscOutcome::Unresolved);
        }
        let final_r = last.radius;
        if final_r < 5e-7 {
            // verified clearance has vanished to zero in the mesh
            return Ok(DiscOutcome::Outside);
        }
        if final_r >= half_least {
            return Ok(if self.loaded_covers(c, s, half_least + 1e-4) {
                DiscOutcome::Wide(c)
            } else {
                DiscOutcome::Unresolved
            });
        }
        let p = pull(segs, c, final_r, 0.02 * final_r + 1e-7)?;
        if p.g.len() <= critical.max(CRITICAL) + 1e-6 && p.count >= 2 {
            let is_floor = self.is_level && is_floor_disc(segs, c, final_r);
            let disc = Disc {
                s,
                c,
                w: 2.0 * final_r,
                along: p.across.left(),
                contacts: p.contacts,
                enclosed: p.enclosed,
            };
            return Ok(DiscOutcome::Held { disc, is_floor });
        }
        if p.count == 1
            && final_r < 2e-4
            && !self.is_material_at(segs, c + p.g * (1e-5_f64.max(0.25 * final_r)), s)
        {
            // degenerate mesh seam where moving microscopically inward from the sole boundary
            // contact immediately exits the solid
            return Ok(DiscOutcome::Outside);
        }
        Ok(DiscOutcome::Unresolved)
    }

    /// What a disc is where the cut has no boundary near it
    fn settled_alone(&self, c: V2, s: f64) -> DiscOutcome {
        let s_above = s + 1e-7;
        let is_in = match self.mesh.side_of(c, s_above, self.place(c, s_above)) {
            Side::Material => true,
            Side::Air => false,
            Side::Open => self.inside(c, s_above),
        };
        if !is_in {
            DiscOutcome::Outside
        } else if self.loaded_covers(c, s, 0.5 * self.least + 1e-4) {
            DiscOutcome::Wide(c)
        } else {
            DiscOutcome::Unresolved
        }
    }

    /// Climbs to a larger clearance until the contacts hold the disc
    ///
    /// A disc stays in the material that it starts in, as no step crosses the boundary
    fn climb(
        &mut self,
        (mut c, mut r): (V2, f64),
        s: f64,
        critical: f64,
        segs: &mut Vec<Seg>,
        local: &mut Vec<Seg>,
    ) -> Result<Climb, ShapeError> {
        let half_least = 0.5 * self.least;
        let empty = |me: &Self| {
            Climb::Ends(if matches!(me.mesh.coverage, Coverage::Whole) {
                DiscOutcome::Outside
            } else {
                DiscOutcome::Unresolved
            })
        };
        for (slack, most_moves, most_cuts) in [(0.03, 128, 14), (1e-3, 64, 18), (1e-6, 64, 24)] {
            for _ in 0..most_moves {
                check_budget()?;
                if r >= half_least {
                    if !self.loaded_covers(c, s, half_least + 1e-4) {
                        self.load(c, s, half_least + 0.1);
                        self.cut_into(s, segs);
                        if segs.is_empty() {
                            return Ok(empty(self));
                        }
                        r = radius(segs, c);
                    }
                    if r >= half_least {
                        return Ok(Climb::Ends(DiscOutcome::Wide(c)));
                    }
                }
                let p = pull(segs, c, r, slack * r + 1e-9)?;
                let l = p.g.len();
                if (l <= critical && p.count >= 2) || l <= 1e-12 {
                    break;
                }
                let way = p.g * (1.0 / l);
                let mut hi = (4.0 * r).max(1e-3).min(half_least);
                let tol = 1e-10 * r.max(1e-3);
                let needed = r + 2.0 * hi + 1e-4;
                if !self.loaded_covers(c, s, needed) {
                    self.load(c, s, needed.max(half_least));
                    self.cut_into(s, segs);
                    if segs.is_empty() {
                        return Ok(empty(self));
                    }
                    r = radius(segs, c);
                    continue;
                }
                let reach = r + 2.0 * hi + 1e-7;
                let reach_sq = reach * reach;
                local.clear();
                local.extend(
                    segs.iter()
                        .filter(|g| dist_sq(c, g.a, g.b) <= reach_sq)
                        .copied(),
                );
                // the nearest crossing along `way` bounds the step, so golden section on an
                // unsigned radius never jumps across a thin wall into air or another lobe
                let crossing = local
                    .iter()
                    .filter_map(|g| ray_segment_hit(c, way, g.a, g.b))
                    .fold(f64::INFINITY, f64::min);
                hi = hi.min(0.99 * crossing);
                let gain = |t: f64| radius(local, c + way * t) - critical * t;
                while hi > tol && gain(0.25 * hi) <= r {
                    hi *= 0.25;
                }
                let t = highest(gain, hi, tol, most_cuts);
                let next_c = c + way * t;
                let next = Clearance::of(local, next_c);
                if next.radius <= r + 1e-11 * r.max(1e-3)
                    || !self.is_material(next, self.mesh.coverage, next_c, s)
                {
                    break;
                }
                c = next_c;
                r = next.radius;
            }
        }
        Ok(Climb::Stands(c))
    }

    fn disc(&mut self, c: V2, s: f64) -> Result<DiscOutcome, ShapeError> {
        self.settle_verified(c, s, CRITICAL)
    }

    /// How the contacts carry a disc horizontally per mm of height
    fn drift(segs: &[Seg], d: &Disc) -> V2 {
        let across = d.along.left();
        let (mut a, mut n) = (0.0, 0.0);
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        let limit_sq = (0.51 * d.w + 1e-6) * (0.51 * d.w + 1e-6);
        for g in segs {
            let q = near(d.c, g.a, g.b);
            let diff = d.c - q;
            let far_sq = diff.dot(diff);
            if far_sq > limit_sq || far_sq == 0.0 {
                continue;
            }
            let far = far_sq.sqrt();
            let e = g.b - g.a;
            let l = e.len();
            let u = diff * (1.0 / far);
            let t = if l > 0.0 { (q - g.a).len() / l } else { 0.0 };
            let v = g.va + (g.vb - g.va) * t;
            let au = across.dot(u);
            let m = v.dot(u) / au.abs().max(0.3) * au.signum();
            lo = lo.min(m);
            hi = hi.max(m);
            let al = d.along.dot(u);
            if al.abs() > 0.3 {
                a += v.dot(u) / al;
                n += 1.0;
            }
        }
        if !lo.is_finite() {
            return v2(0.0, 0.0);
        }
        across * (0.5 * (lo + hi)) + d.along * if n > 0.0 { a / n } else { 0.0 }
    }

    /// How a stroke ends that is much wider a little farther on, where `v` is its drift that way
    fn jump_end(
        &mut self,
        segs: &[Seg],
        next_segs: &mut Vec<Seg>,
        d: Disc,
        v: V2,
        step: f64,
    ) -> End {
        let (next_c, next_s) = (d.c + v * step.abs(), d.s + step);
        self.load(next_c, next_s, 0.5 * self.least);
        self.cut_into(next_s, next_segs);
        let is_inside = self.is_material_at(next_segs, next_c, next_s);
        classify_jump(segs, next_segs, d, step, is_inside)
    }

    /// Whether a flat horizontal cap face covers `(c, s)` facing `way` (`+1` top cap, `-1` bottom)
    fn has_cap_face(&self, c: V2, s: f64, way: f64, width: f64) -> bool {
        let z_tol = 5e-4;
        let margin = 0.25 * width + 1e-4;
        for tri in &self.mesh.tris {
            if tri.nz * way <= 1.0 - 1e-6 || (tri.z_hi - tri.z_lo) > 1e-4 {
                continue;
            }
            if (tri.z_lo - s).abs() > z_tol && (tri.z_hi - s).abs() > z_tol {
                continue;
            }
            if point_near_tri_2d(c, tri.p[0].0, tri.p[1].0, tri.p[2].0, margin) {
                return true;
            }
        }
        false
    }

    /// Follows a held disc up (`way = 1.0`) or down (`way = -1.0`) until it reaches `least`,
    /// splits/joins a branch, ends in air/solid, or hits a limit/unresolved transition
    fn follow(&mut self, from: Disc, way: f64) -> Result<(Vec<Disc>, End), ShapeError> {
        let mut out = vec![from];
        let mut segs = Vec::new();
        let mut next_segs = Vec::new();
        let max_ds = self.max_step();
        let mut steps = 0usize;
        // the nearest height ahead that is known to be wide
        let mut wide_from = way * f64::INFINITY;
        loop {
            check_budget()?;
            let d = out[out.len() - 1];
            if d.w >= self.least - 1e-9 {
                return Ok((out, End::Arrives));
            }
            if way < 0.0 && d.s <= self.floor + 2e-5 {
                return Ok((out, End::Lands));
            }
            if steps >= self.effort.max_steps() {
                return Ok((out, End::Unknown));
            }
            steps += 1;

            self.load(d.c, d.s, 0.5 * self.least);
            self.cut_into(d.s, &mut segs);
            let v = Self::drift(&segs, &d);
            let v_len = v.len();
            let v = if v_len > 30.0 { v * (30.0 / v_len) } else { v };
            let mut ds = (0.25 * d.w / v.len().max(0.05)).clamp(1e-4, max_ds);
            // stop just before any nearby mesh vertex where the slope can jump, and go over it in one
            // short step
            for tri in &self.mesh.tris {
                for &(xy, z) in &tri.p {
                    let h = (z - d.s) * way;
                    let until = if h > 1e-3 { h - 1e-5 } else { h + 1e-5 };
                    if h > 0.0 && until < ds && xy.distance_to(d.c) < 0.5 * d.w + 0.1 {
                        ds = until;
                    }
                }
            }
            // stop just before the limit too, as a step into wide material only tells that the limit is
            // passed somewhere on the way
            if let Some(far) = until_wide(&out, self.least)
                && far < ds
            {
                ds = (far - 5e-5).max(1e-4);
            }
            if way * (wide_from - d.s) > 0.0 {
                ds = ds.min((0.5 * way * (wide_from - d.s)).max(1e-4));
            }
            let ds = ds.max(2e-5);
            let mut ds = if way < 0.0 {
                ds.min((d.s - self.floor).max(1e-5))
            } else {
                ds
            };

            let crit = if d.enclosed { 1e-4 } else { CRITICAL };
            let go = |me: &mut Self, step: f64| -> Result<DiscOutcome, ShapeError> {
                let nc = d.c + v * (way * step);
                let ns = d.s + way * step;
                Ok(match me.settle_verified(nc, ns, crit)? {
                    DiscOutcome::Outside => match me.regain_same_branch(d, ns, 0.5 * d.w + step)? {
                        DiscOutcome::Held { disc, is_floor } if disc.w <= d.w + 4.0 * step => {
                            DiscOutcome::Held { disc, is_floor }
                        }
                        DiscOutcome::Unresolved => DiscOutcome::Unresolved,
                        _ => DiscOutcome::Outside,
                    },
                    other => other,
                })
            };
            let mut n = go(self, ds)?;
            // whether twice as far ahead is known to be outside
            let mut ends_next = false;
            loop {
                match n {
                    DiscOutcome::Held { is_floor: true, .. } => {
                        return Ok((out, End::Arrives));
                    }
                    DiscOutcome::Wide(_) => {
                        wide_from = d.s + way * ds;
                        ends_next = false;
                        if ds > 1e-4 {
                            ds *= 0.5;
                            n = go(self, ds)?;
                            continue;
                        }
                        if self.least - d.w <= ROUNDED
                            || until_wide(&out, self.least).is_some_and(|h| h <= ds)
                        {
                            return Ok((out, End::Arrives));
                        }
                        let end = self.jump_end(&segs, &mut next_segs, d, v * way, way * ds);
                        return Ok((out, end));
                    }
                    DiscOutcome::Held {
                        disc: far,
                        is_floor: false,
                    } => {
                        if ds <= 1e-4 {
                            let gain = far.w - d.w;
                            let is_other = gain > 0.03 * self.least || has_closed(&out);
                            if is_other && gain > 10.0 * ds {
                                let end =
                                    self.jump_end(&segs, &mut next_segs, d, v * way, way * ds);
                                return Ok((out, end));
                            }
                            out.push(far);
                            break;
                        }
                        let m = go(self, 0.5 * ds)?;
                        if let DiscOutcome::Held {
                            disc: mid,
                            is_floor: false,
                        } = m
                            && (mid.w - 0.5 * (d.w + far.w)).abs() <= 5e-3 * self.least
                            && mid.w < self.least
                        {
                            out.push(mid);
                            out.push(far);
                            break;
                        }
                        ends_next = false;
                        ds *= 0.5;
                        n = m;
                    }
                    DiscOutcome::Outside if ds > 2e-5 => {
                        ends_next = true;
                        ds *= 0.5;
                        n = go(self, ds)?;
                    }
                    DiscOutcome::Unresolved if ds > 2e-5 => {
                        ends_next = false;
                        ds *= 0.5;
                        n = go(self, ds)?;
                    }
                    DiscOutcome::Unresolved if !ends_next => {
                        return Ok((out, End::Unknown));
                    }
                    // no disc settles right at the point where a strand vanishes, but it does end there
                    DiscOutcome::Outside | DiscOutcome::Unresolved => {
                        // a hanging rib can graze the face of its support without landing on it
                        let across = d.along.left();
                        let next_c = d.c + v * (way * ds);
                        let next_s = d.s + way * (ds + 1e-5);
                        self.load(next_c, next_s, 0.5 * self.least);
                        self.cut_into(next_s, &mut next_segs);
                        let solid_at = |p: V2| {
                            let near = Clearance::of(&next_segs, p);
                            near.radius.is_finite()
                                && near.radius > 1e-4
                                && self.is_material(near, self.mesh.coverage, p, next_s)
                        };
                        if solid_at(next_c) {
                            return Ok((out, End::Lands));
                        }
                        // one flank can rest on a ledge. At a saddle the center enters air
                        // between two branches that continue on opposite sides
                        let [left, right] = [-1.0, 1.0].map(|side| {
                            [0.25, 0.45]
                                .into_iter()
                                .any(|f| solid_at(next_c + across * (side * d.w * f)))
                        });
                        let split =
                            left && right && !self.is_material_at(&next_segs, next_c, next_s);
                        if (left || right) && !split {
                            return Ok((out, End::Lands));
                        }
                        let cap_s = d.s + way * ds;
                        self.load(d.c, cap_s, 0.5 * self.least);
                        let has_cap = self.has_cap_face(d.c, cap_s, way, d.w);
                        let end = if !has_cap && is_vanishing(&out, d) {
                            End::Vanishes
                        } else {
                            End::Cap(d.w)
                        };
                        return Ok((out, end));
                    }
                }
            }
        }
    }

    /// Recovers a settled disc at height `s` strictly on boundary segments belonging to the same
    /// branch (`d.contacts` or immediately adjacent to `d.c` within `far`)
    fn regain_same_branch(&mut self, d: Disc, s: f64, far: f64) -> Result<DiscOutcome, ShapeError> {
        self.load(d.c, s, 0.5 * self.least);
        let mut segs = std::mem::take(&mut self.segs_buf);
        let mut local = std::mem::take(&mut self.local_buf);
        self.cut_into(s, &mut segs);
        let near_sq = (2.0 * far + 0.01) * (2.0 * far + 0.01);
        local.clear();
        for &g in &segs {
            if dist_sq(d.c, g.a, g.b) <= near_sq {
                local.push(g);
            }
        }
        let mut best: Option<(f64, V2)> = None;
        let far_sq = far * far;
        // prefer segments matching the tracked boundary sheets before falling back to immediate
        // adjacent faces when a smooth curved wall steps across a facet edge
        for same_sheet_only in [true, false] {
            for g in &local {
                check_budget()?;
                if same_sheet_only && g.sheet != d.contacts[0] && g.sheet != d.contacts[1] {
                    continue;
                }
                let q0 = near(d.c, g.a, g.b);
                let d0 = q0 - d.c;
                if d0.dot(d0) >= far_sq {
                    continue;
                }
                let e = g.b - g.a;
                let el = e.len();
                if el == 0.0 {
                    continue;
                }
                // solid lies strictly on the LEFT of `a -> b`
                let inward = e.left() * (1.0 / el);
                for q in [q0, g.a, g.b, (g.a + g.b) * 0.5] {
                    let dq = q - d.c;
                    if dq.dot(dq) >= far_sq {
                        continue;
                    }
                    for t in [1e-5, 1e-3] {
                        let p = q + inward * t;
                        let near = Clearance::of(&local, p);
                        if near.radius > 1e-7
                            && best.is_none_or(|b| near.radius > b.0)
                            && self.is_material(near, self.mesh.coverage, p, s)
                        {
                            best = Some((near.radius, p));
                        }
                    }
                }
            }
            if best.is_some() {
                break;
            }
        }
        self.segs_buf = segs;
        self.local_buf = local;
        match best {
            Some((_, p)) => self.disc(p, s),
            None => Ok(DiscOutcome::Outside),
        }
    }

    /// Loads a larger cut without evicting the smaller mesh used for tracking
    fn expanded_cut(
        &mut self,
        first: Disc,
        reach: f64,
        segs: &mut Vec<Seg>,
        faces: &mut Vec<(Triangle, usize)>,
    ) -> Coverage {
        let mut wide = std::mem::take(&mut self.wide);
        let at = self.place(first.c, first.s);
        let want = reach.min(self.solid_diag + 0.1);
        if !wide.coverage.covers(at, want) {
            self.fill(&mut wide, at, want);
        }
        std::mem::swap(&mut self.mesh, &mut wide);
        self.cut_into(first.s, segs);
        std::mem::swap(&mut self.mesh, &mut wide);
        self.wide = wide;
        faces.clear();
        faces.extend(segs.iter().enumerate().map(|(i, g)| (g.face, i)));
        faces.sort_unstable_by_key(|&(face, _)| face);
        self.wide.coverage
    }

    /// The width at a place of the walk along a corner, also after that leaves the original cut.
    /// None in air
    fn width_at(
        &mut self,
        c: V2,
        s: f64,
        coverage: Coverage,
        segs: &[Seg],
        nearby: &mut LocalCut,
    ) -> Option<f64> {
        let (segs, coverage) = self.cut_around(c, s, coverage, segs, nearby);
        let near = Clearance::of(segs, c);
        self.is_material(near, coverage, c, s)
            .then_some(2.0 * near.radius)
    }

    /// The cut that has every edge as near to a place as the width matters, which is the given one if
    /// that reaches so far
    fn cut_around<'s>(
        &mut self,
        c: V2,
        s: f64,
        coverage: Coverage,
        segs: &'s [Seg],
        nearby: &'s mut LocalCut,
    ) -> (&'s [Seg], Coverage) {
        let point = self.place(c, s);
        let needed = (0.5 * self.least).min(self.solid_diag + 0.1);
        if coverage.covers(point, needed) {
            (segs, coverage)
        } else {
            if !nearby.coverage.covers(point, needed) {
                self.load(c, s, self.least);
                self.cut_into(s, &mut nearby.segments);
                nearby.coverage = self.mesh.coverage;
            }
            (&nearby.segments[..], nearby.coverage)
        }
    }

    /// How long the tip is that a flat or a round end closes, if a disc lies in it
    ///
    /// Its two sides have to open steadily up to the limit, with nothing between them that takes the
    /// room, and the body has to be wide where they get there
    fn free_tip(
        &mut self,
        end: &FreeEnd,
        first: Disc,
        coverage: Coverage,
        segs: &[Seg],
    ) -> Result<Option<f64>, ShapeError> {
        let s = first.s;
        let Some(mut curve) = end.opening(self.least)? else {
            return Ok(None);
        };
        let start = end.shoulder();
        let length = curve[curve.len() - 1].0;
        let run = start + length;
        if !end.holds(first.c, run + self.least) || !is_tip(&curve, self.least, false) {
            return Ok(None);
        }
        let mut nearby = LocalCut::default();
        let Some(ahead) = end.ahead() else {
            return Ok(None);
        };
        let (near_segs, near_coverage) = self.cut_around(ahead, s, coverage, segs, &mut nearby);
        if self.is_material(Clearance::of(near_segs, ahead), near_coverage, ahead, s) {
            return Ok(None);
        }

        let half = 0.5 * self.least;
        let step = (0.1 * self.least).clamp(0.02, 0.05);
        let steps = (length / step).ceil() as usize;
        for i in 0..=steps {
            check_budget()?;
            let behind = (i as f64 * step).min(length);
            let (Some(mid), Some(span)) = (end.middle(start + behind), end.span(start + behind))
            else {
                return Ok(None);
            };
            let (near_segs, near_coverage) = self.cut_around(mid, s, coverage, segs, &mut nearby);
            let room = 2.0 * end.room(mid, near_segs, half);
            if !self.is_material(Clearance::of(near_segs, mid), near_coverage, mid, s) {
                return Ok(None);
            }
            if room < span.min(self.least) - ROUNDED {
                // something is right behind the end, or where the tip should be wide
                if i == 0 || i == steps {
                    return Ok(None);
                }
                curve.push((behind, room));
            }
        }
        curve.sort_by(|a, b| a.0.total_cmp(&b.0));
        if !is_tip(&curve, self.least, false) {
            return Ok(None);
        }

        // sides that open fast are far apart before there is room for a disc between them
        for i in 0..=(self.least / step).ceil() as usize {
            let depth = run + i as f64 * step;
            let Some(mid) = end.middle(depth) else {
                break;
            };
            if !end.stays_open(run, depth, self.least - ROUNDED)? {
                break;
            }
            if let DiscOutcome::Wide(wide) = self.disc(mid, s)? {
                // a disc is a little smaller than the way across between sides that lean, so the tip
                // ends where one of the full width fits
                let far = end.depth(wide).max(depth);
                let is_tip =
                    end.holds(first.c, far) && end.stays_open(run, far, self.least - ROUNDED)?;
                return Ok(is_tip.then_some(far));
            }
        }
        Ok(None)
    }

    /// Exact boundary-geometry check for whether `first` sits inside an acute 2D corner (where two
    /// boundary chains meet at a zero-width vertex with no blunt cap):
    /// - corners opening at `>= OPENS` into wide material return `CornerResolution::Wide`,
    /// - corners peaking at an enclosed incenter (or widening at `>= OPENS` into a body) return
    ///   `CornerResolution::Body`,
    /// - slow thin blades (`< OPENS`) that eventually reach `least` return the canonical disc one
    ///   layer (`SKIN`) inside the sharp apex so their width is rotation- and seed-invariant
    fn resolve_2d_corner(&mut self, first: Disc) -> Result<CornerResolution, ShapeError> {
        check_budget()?;
        self.load(first.c, first.s, 0.5 * self.least);
        let mut segs = Vec::new();
        self.cut_into(first.s, &mut segs);
        let mut coverage = self.mesh.coverage;
        if segs.is_empty() {
            return Ok(CornerResolution::Keep(first));
        }
        let r0 = 0.5 * first.w;
        let pull = pull(&segs, first.c, r0, 0.02 * r0 + 1e-7)?;
        // an enclosed incenter (3+ contacts surrounding origin, e.g. a small triangle) is already
        // at its widest local circle and is never a 2D corner tip
        if pull.enclosed {
            return Ok(CornerResolution::Keep(first));
        }
        let Some((seg_a, seg_b)) = pull.pair else {
            return Ok(CornerResolution::Keep(first));
        };
        let initial_reach =
            (self.least / OPENS).min(self.solid_diag) + self.least.min(self.solid_diag);
        let mut face_map: Vec<(Triangle, usize)> =
            segs.iter().enumerate().map(|(i, g)| (g.face, i)).collect();
        face_map.sort_unstable_by_key(|&(face, _)| face);
        let lookup = |map: &[(Triangle, usize)], face: Triangle| -> Option<usize> {
            map.binary_search_by_key(&face, |&(f, _)| f)
                .ok()
                .map(|pos| map[pos].1)
        };

        let max_tip_arc = (2.0 * self.least / 0.005)
            .min(self.solid_diag)
            .max(20.0 * first.w);
        let mut expanded_once = false;
        let face_a = segs[seg_a].face;
        let face_b = segs[seg_b].face;
        let mut pairs = [(face_a, face_b), (face_b, face_a)];
        let mut pi = 0usize;
        while pi < pairs.len() {
            check_budget()?;
            let (start_face, end_face) = pairs[pi];
            let (Some(start_idx), Some(end_idx)) =
                (lookup(&face_map, start_face), lookup(&face_map, end_face))
            else {
                pi += 1;
                continue;
            };
            let s0 = segs[start_idx];
            let e0 = s0.b - s0.a;
            let e0_len = e0.len();
            if e0_len <= 1e-12 {
                pi += 1;
                continue;
            }
            let sign = if e0.dot(first.along) >= 0.0 {
                1.0
            } else {
                -1.0
            };
            let toward_end = first.along * sign;

            // walk the exact 2D boundary loop via `next_face` from `start_idx` to `end_idx`
            let mut chain = vec![start_idx];
            let mut cur = start_idx;
            let mut arc = 0.0;
            let mut reached = false;
            let mut hit_unloaded = false;
            for _ in 0..2048 {
                let Some(next) = lookup(&face_map, segs[cur].next_face) else {
                    hit_unloaded = true;
                    break;
                };
                if next == start_idx {
                    break;
                }
                chain.push(next);
                if next == end_idx {
                    reached = true;
                    break;
                }
                arc += segs[next].a.distance_to(segs[next].b);
                if arc > max_tip_arc {
                    break;
                }
                cur = next;
            }
            if !reached && hit_unloaded && !expanded_once && !matches!(coverage, Coverage::Whole) {
                expanded_once = true;
                let extra = initial_reach.max(0.5 * self.least);
                coverage = self.expanded_cut(first, extra, &mut segs, &mut face_map);
                // retry from the first pair with the expanded local cut
                pairs = [(face_a, face_b), (face_b, face_a)];
                pi = 0;
                continue;
            }
            pi += 1;
            if !reached || chain.len() < 2 {
                continue;
            }

            // locate the apex vertex `V = segs[chain[m]].b` farthest along `toward_end`
            let mut apex_m = 0usize;
            let mut best_proj = f64::NEG_INFINITY;
            for m in 0..(chain.len() - 1) {
                let v = segs[chain[m]].b;
                let proj = (v - first.c).dot(toward_end);
                if proj > best_proj {
                    best_proj = proj;
                    apex_m = m;
                }
            }
            if best_proj <= 0.0 {
                continue;
            }
            let apex = segs[chain[apex_m]].b;
            if apex.distance_to(segs[chain[apex_m + 1]].a) > 1e-3 {
                continue;
            }

            // both sides of a sharp tip advance all the way to its apex
            let advances = |idx: usize, way: V2| {
                let d = segs[idx].b - segs[idx].a;
                d.len() <= VANISHES || d.dot(way) > 0.25 * d.len()
            };
            let away = toward_end * -1.0;
            if !chain[..=apex_m].iter().all(|&i| advances(i, toward_end))
                || !chain[apex_m + 1..].iter().all(|&i| advances(i, away))
            {
                let faces = [chain[apex_m], chain[apex_m + 1]].map(|i| segs[i].face);
                let far = self.least / OPENS + 2.0 * self.least;
                let sides = |segs: &[Seg], map: &[(Triangle, usize)]| {
                    let [right, left] = faces.map(|face| lookup(map, face));
                    let from = |start, is_right| {
                        collect_chain_away(segs, |f| lookup(map, f), start, is_right, away, far)
                    };
                    Some((from(right?, true), from(left?, false)))
                };
                let mut found = sides(&segs, &face_map);
                if found
                    .as_ref()
                    .is_some_and(|(r, l)| r.is_cut_off || l.is_cut_off)
                    && !matches!(coverage, Coverage::Whole)
                {
                    let extra = (4.0 * initial_reach).min(24.0).min(self.solid_diag + 0.1);
                    coverage = self.expanded_cut(first, extra, &mut segs, &mut face_map);
                    found = sides(&segs, &face_map);
                }
                if let Some((right, left)) = found {
                    let end = FreeEnd::new(apex, toward_end, right, left);
                    if let Some(run) = self.free_tip(&end, first, coverage, &segs)? {
                        return Ok(CornerResolution::Wide { first, run });
                    }
                }
                continue;
            }

            // walk the two boundary chains away from `apex` to measure the real 2D opening rate
            let u_max = (self.least / 0.002).min(self.solid_diag).max(self.least);
            let left_face = segs[chain[apex_m]].face;
            let right_face = segs[chain[apex_m + 1]].face;
            let mut nearby = LocalCut::default();
            let mut expanded = false;
            let mut left = chain[apex_m];
            let mut right = chain[apex_m + 1];
            let (sides, opening) = loop {
                let l =
                    collect_chain_away(&segs, |f| lookup(&face_map, f), left, true, away, u_max);
                let r =
                    collect_chain_away(&segs, |f| lookup(&face_map, f), right, false, away, u_max);
                let is_cut_off = l.is_cut_off || r.is_cut_off;
                let sides = CornerSides {
                    left: l.points,
                    right: r.points,
                };
                let opening = sides.opening(first, self.least, u_max, |mid| {
                    self.width_at(mid, first.s, coverage, &segs, &mut nearby)
                })?;
                // a wide section ends the tip even if its sides go beyond the loaded faces
                if matches!(opening, Some(Opening::Wide { .. }))
                    || expanded
                    || !is_cut_off
                    || matches!(coverage, Coverage::Whole)
                {
                    break (sides, opening);
                }
                let extra = (4.0 * initial_reach).min(24.0).min(self.solid_diag + 0.1);
                coverage = self.expanded_cut(first, extra, &mut segs, &mut face_map);
                let (Some(li), Some(ri)) =
                    (lookup(&face_map, left_face), lookup(&face_map, right_face))
                else {
                    break (sides, opening);
                };
                (left, right) = (li, ri);
                expanded = true;
            };

            // a finite strand may have its widest disc off the line between the two sides
            let (end, center) = match opening {
                Some(Opening::Wide { u, mid }) => (u, mid),
                Some(Opening::Peak { u, mid }) => match self.settle_verified(mid, first.s, 1e-4)? {
                    DiscOutcome::Wide(center) => (u, center),
                    DiscOutcome::Held {
                        disc,
                        is_floor: false,
                    } if (disc.enclosed && disc.w > first.w + 1e-4)
                        || (disc.w > 1.05 * first.w && disc.w / u >= OPENS - 1e-4) =>
                    {
                        // a lobe narrower than the limit also ends at its widest section
                        if apex.distance_to(first.c) > apex.distance_to(disc.c) {
                            return Ok(CornerResolution::Keep(first));
                        }
                        return Ok(CornerResolution::Body(disc));
                    }
                    _ => continue,
                },
                None => continue,
            };
            if let Some(run) = sides.tip_run(self.least, end, center, |mid| {
                self.width_at(mid, first.s, coverage, &segs, &mut nearby)
            })? {
                return Ok(CornerResolution::tip(apex, run, first));
            }

            // report a blade one layer inside the apex, independently of the starting disc
            let c = sides.middle(SKIN.min(0.5 * end));
            if c.distance_to(first.c) > 1e-4
                && self.inside(c, first.s)
                && let DiscOutcome::Held {
                    disc,
                    is_floor: false,
                } = self.disc(c, first.s)?
                && disc.w < self.least - ROUNDED
            {
                return Ok(CornerResolution::Body(disc));
            }
            return Ok(CornerResolution::Keep(first));
        }
        Ok(CornerResolution::Keep(first))
    }

    /// Exact boundary-geometry rib reach at one height: ray-casts against cut segments for the air
    /// exit and evaluates exact vertex-projection intervals for wide-wall entry (no fixed 0.04 mm
    /// stepping)
    fn rib_reach_at(&mut self, d: &Disc) -> Result<Option<f64>, ShapeError> {
        check_budget()?;
        let needed = LONGEST_RIB + self.least;
        self.load(d.c, d.s, needed);
        let mut segs = Vec::new();
        self.cut_into(d.s, &mut segs);
        if segs.is_empty() {
            return Ok(None);
        }
        let coverage = self.mesh.coverage;
        let has = |c: V2| self.is_material(Clearance::of(&segs, c), coverage, c, d.s);
        let across = d.along.left();
        let half = 0.5 * self.least;
        let lat_limit = self.least + 0.1;

        let one = |way: f64| -> Result<Option<RibEnd>, ShapeError> {
            let dir = d.along * way;
            // a disc can slide down the taper into the wall, so test the fixed section
            // and allow a full disc just behind it at the wall face
            let is_wide = |t: f64| {
                let c = d.c + dir * t;
                let near = Clearance::of(&segs, c);
                if !self.is_material(near, coverage, c, d.s) {
                    return false;
                }
                if near.radius >= half - 5e-7 {
                    return true;
                }
                let back = c + dir * half;
                let support = Clearance::of(&segs, back);
                support.radius >= half - 5e-7
                    && self.is_material(support, coverage, back, d.s)
                    && [across, across * -1.0].into_iter().all(|side| {
                        segs.iter().all(|g| {
                            ray_segment_hit(c, side, g.a, g.b).is_none_or(|hit| hit >= half - 5e-7)
                        })
                    })
            };
            // exact ray-to-boundary air exit
            let mut hits: Vec<f64> = segs
                .iter()
                .filter_map(|g| ray_segment_hit(d.c, dir, g.a, g.b))
                .filter(|&t| t <= LONGEST_RIB)
                .collect();
            hits.sort_by(f64::total_cmp);
            let mut t_air: Option<f64> = None;
            for h in hits {
                check_budget()?;
                if !has(d.c + dir * (h + 1e-4)) {
                    t_air = Some(h);
                    break;
                }
            }
            let t_limit = t_air.unwrap_or(LONGEST_RIB);

            // collect exact critical `t` knots from vertices of segments near the ray
            let mut knots = vec![0.0, t_limit];
            for g in &segs {
                for p in [g.a, g.b] {
                    let rel = p - d.c;
                    if rel.dot(across).abs() <= lat_limit {
                        let proj = rel.dot(dir);
                        if proj > 1e-6 && proj < t_limit - 1e-6 {
                            knots.push(proj);
                        }
                    }
                }
            }
            knots.sort_by(f64::total_cmp);
            knots.dedup_by(|a, b| (*a - *b).abs() < 1e-5);

            // check each vertex-free interval (both midpoint and end) for wide-wall entry before
            // hitting air
            let mut prev = 0.0;
            for &t in knots.iter().skip(1) {
                let end_t = if t_air.is_some() && (t - t_limit).abs() < 1e-7 {
                    (t - 1e-4).max(prev)
                } else {
                    t
                };
                if end_t <= prev + 1e-7 {
                    prev = t;
                    continue;
                }
                for probe_t in [0.5 * (prev + end_t), end_t] {
                    check_budget()?;
                    if is_wide(probe_t) {
                        let (mut lo, mut hi) = (prev, probe_t);
                        for _ in 0..16 {
                            check_budget()?;
                            let mid = 0.5 * (lo + hi);
                            if is_wide(mid) {
                                hi = mid;
                            } else {
                                lo = mid;
                            }
                        }
                        return Ok(Some(RibEnd::Wall(hi)));
                    }
                }
                prev = t;
            }
            Ok(t_air.map(RibEnd::Air))
        };

        let (Some(ahead), Some(behind)) = (one(1.0)?, one(-1.0)?) else {
            return Ok(None);
        };
        Ok(match (ahead, behind) {
            (RibEnd::Air(a), RibEnd::Wall(b)) | (RibEnd::Wall(b), RibEnd::Air(a)) => Some(a + b),
            _ => None,
        })
    }

    /// Finds a disc in the material that a start is about
    ///
    /// A start can lie on the boundary or in air. Where two sides of a strand come closest at its
    /// blunt end, that is on the end face itself, and rounding decides on which side. There is
    /// material right beside the faces of the start though, so the search goes on there
    fn seat(&mut self, start: &ThinStart, c: V2, s: f64) -> Result<Seat, ShapeError> {
        let [low, high] = start.heights;
        for nudge in [0.0, 1e-4, -1e-4, 5e-4, -5e-4] {
            let height = s + nudge;
            if nudge != 0.0 && (height <= low || height >= high) {
                continue;
            }
            let seat = Seat::from(self.disc(c, height)?);
            if !matches!(seat, Seat::Lost) {
                return Ok(seat);
            }
        }
        if !self.can_settle() {
            return Ok(Seat::Lost);
        }
        for seed in self.seeds_beside(start.origin, c, s) {
            let seat = Seat::from(self.disc(seed, s)?);
            if !matches!(seat, Seat::Lost) {
                return Ok(seat);
            }
        }
        if self.can_settle() && high - low <= ONE_CORNER {
            return Ok(Seat::Corner);
        }
        Ok(Seat::Lost)
    }

    /// Places in the material right beside the faces of a start, the nearest ones first
    fn seeds_beside(&mut self, origin: ThinOrigin, c: V2, s: f64) -> Vec<V2> {
        let (faces, count) = match origin {
            ThinOrigin::Faces([a, b]) => ([a, b, b], 2),
            ThinOrigin::CornerFace {
                corner: [a, b],
                face,
            } => ([a, b, face], 3),
            ThinOrigin::Section { face } => ([face; 3], 1),
        };
        let faces = &faces[..count];
        // the faces themselves say how far the search has to go
        let centre = self.place(c, s);
        let reach = faces
            .iter()
            .map(|&f| {
                let corners = self.solid.triangle(f);
                let far = corners.map(|p| (p - centre).len());
                far[0].max(far[1]).max(far[2])
            })
            .fold(0.0, f64::max);
        let mut segs = Vec::new();
        let mut wide = Mesh::default();
        let want = reach.min(SEED_REACH * self.least);
        self.fill(&mut wide, centre, want.min(self.solid_diag + 0.1));
        std::mem::swap(&mut self.mesh, &mut wide);
        self.cut_into(s, &mut segs);
        let mut seeds: Vec<(f64, V2)> = Vec::new();
        for g in segs.iter().filter(|g| faces.contains(&g.face)) {
            let e = g.b - g.a;
            let long = e.len();
            if long == 0.0 {
                continue;
            }
            let at = near(c, g.a, g.b);
            let middle = (g.a + g.b) * 0.5 - at;
            let room = middle.len();
            let inward = e.left() * (1.0 / long);
            // another face can start at a right angle or in a sharp corner there, so it goes along
            // the face as well
            for along in [0.0, 1e-3, 1e-2, 0.1, room] {
                let along = along.min(room);
                let aside = middle * (along / room.max(f64::MIN_POSITIVE));
                for depth in [1e-3, 1e-5] {
                    let p = at + inward * depth + aside;
                    let clear = Clearance::of(&segs, p);
                    if clear.radius > 1e-7 && self.is_material(clear, self.mesh.coverage, p, s) {
                        seeds.push((along, p));
                    }
                }
            }
        }
        std::mem::swap(&mut self.mesh, &mut wide);
        seeds.sort_by(|a, b| a.0.total_cmp(&b.0));
        seeds.into_iter().map(|(_, p)| p).collect()
    }

    /// Whether there is work left for another disc
    pub(super) fn can_settle(&self) -> bool {
        self.effort.can_settle()
    }

    /// Classifies a kernel [`ThinStart`] carrying its boundary identity and valid height interval
    pub(super) fn verdict_start(&mut self, start: &ThinStart) -> Result<Verdict, ShapeError> {
        let (c, s) = self.in_frame(start.at);
        if let Some(v) = self.seen.of_place(c, s) {
            return Ok(v);
        }
        let seat = self.seat(start, c, s)?;
        Ok(self.judge(seat)?.verdict)
    }

    /// Classifies a confirmed interior cut point from `Cut::narrower_in`
    pub(super) fn verdict_cut(&mut self, at: V3) -> Result<Told, ShapeError> {
        let (c, s) = self.in_frame(at);
        let mut seat = Seat::Lost;
        for nudge in [0.0, 1e-4, -1e-4] {
            seat = Seat::from(self.disc(c, s + nudge)?);
            if !matches!(seat, Seat::Lost) {
                break;
            }
        }
        self.judge(seat)
    }

    fn judge(&mut self, seat: Seat) -> Result<Told, ShapeError> {
        match seat {
            Seat::Held(disc) => self.judge_settled(disc),
            Seat::Wide | Seat::Corner => Ok(Told::here(Verdict::Wide)),
            Seat::Lost => Ok(Told::here(Verdict::Unknown)),
        }
    }

    /// Judges the whole track that a disc is on
    ///
    /// A corner that opens into the body excuses a disc, but only at the heights where the body is
    /// there. The track goes on over a notch that leaves the corner free, so each part of it that
    /// no corner excuses is judged too
    fn judge_settled(&mut self, first: Disc) -> Result<Told, ShapeError> {
        if first.w >= self.least - ROUNDED {
            return Ok(Told::here(Verdict::Wide));
        }
        if let Some(v) = self.seen.of_disc(&first) {
            return Ok(Told::here(v));
        }
        let corner = self.resolve_2d_corner(first)?;
        let Judged { verdict, excused } = self.judge_track(corner)?;
        let mut worst = verdict;
        for part in &excused {
            if matches!(worst, Verdict::Wall { .. }) {
                break;
            }
            // each disc shows for itself that a corner excuses it. Only the look at the other
            // heights is known already
            if let Some(known) = self.searched.of_disc(&part.discs[part.discs.len() / 2]) {
                worst = worst.or_worse(known);
                continue;
            }
            let beyond = self.free_places(part)?;
            if matches!(beyond, Verdict::Wall { .. }) {
                return Ok(Told {
                    verdict: beyond,
                    is_here: false,
                });
            }
            self.searched.add(&part.discs, beyond);
            worst = worst.or_worse(beyond);
        }
        Ok(Told::here(worst))
    }

    /// Judges a disc and what is above and below it, up to where a corner excuses it
    fn judge_track(&mut self, corner: CornerResolution) -> Result<Judged, ShapeError> {
        let (first, corner_run) = match corner {
            CornerResolution::Wide { first, run } => {
                if let Some(known) = self.searched.of_disc(&first) {
                    return Ok(Judged::alone(known));
                }
                (first, Some(run))
            }
            CornerResolution::Body(body) => {
                if body.w >= self.least - ROUNDED {
                    return Ok(Judged::alone(Verdict::Wide));
                }
                if let Some(v) = self.seen.of_disc(&body) {
                    return Ok(Judged::alone(v));
                }
                (body, None)
            }
            CornerResolution::Keep(first) => (first, None),
        };
        if !self.effort.track() {
            return Ok(Judged::alone(Verdict::Unknown));
        }
        if let Some(run) = corner_run {
            let (up, up_end) = self.follow(first, 1.0)?;
            let (down, down_end) = self.follow(first, -1.0)?;
            let is_whole = up_end != End::Unknown && down_end != End::Unknown;
            let discs = down.into_iter().rev().chain(up.into_iter().skip(1));
            return Ok(Judged {
                verdict: if is_whole {
                    Verdict::Wide
                } else {
                    Verdict::Unknown
                },
                excused: vec![Excused {
                    discs: discs.collect(),
                    run,
                }],
            });
        }
        let (judged, whole) = self.build_and_classify(first)?;
        self.seen.add(&whole, judged.verdict);
        Ok(judged)
    }

    /// Judges each stretch where the corner may leave a part of the track free
    fn free_places(&mut self, part: &Excused) -> Result<Verdict, ShapeError> {
        let [first, .., last] = &part.discs[..] else {
            return Ok(Verdict::Wide);
        };
        let around = part.run + self.least;
        let mut heights = vec![first.s];
        let corners = self.corners.get_or_init(|| {
            let mut all: Vec<(V2, f64)> = self
                .solid
                .points()
                .iter()
                .map(|&p| self.in_frame(p))
                .collect();
            all.sort_by(|a, b| a.1.total_cmp(&b.1));
            all
        });
        let from = corners.partition_point(|p| p.1 <= first.s);
        for &(at, s) in corners[from..].iter().take_while(|p| p.1 < last.s) {
            let above = part.discs.partition_point(|d| d.s < s);
            if at.distance_to(part.discs[above].c) < around
                && s - heights[heights.len() - 1] > SLIVER
            {
                heights.push(s);
            }
        }
        heights.push(last.s);
        let mut worst = Verdict::Wide;
        for pair in heights.windows(2) {
            check_budget()?;
            let span = pair[1] - pair[0];
            if span < SLIVER {
                continue;
            }
            let inset = BESIDE_CORNER.min(0.25 * span);
            for s in [pair[0] + 0.5 * span, pair[0] + inset, pair[1] - inset] {
                let above = part.discs.partition_point(|d| d.s < s).max(1);
                let (a, b) = (part.discs[above - 1], part.discs[above]);
                let guess = a.c + (b.c - a.c) * ((s - a.s) / (b.s - a.s));
                let disc = match Seat::from(self.disc(guess, s)?) {
                    Seat::Wide | Seat::Corner => continue,
                    Seat::Lost => {
                        if !self.can_settle() {
                            return Ok(Verdict::Unknown);
                        }
                        worst = Verdict::Unknown;
                        continue;
                    }
                    Seat::Held(disc) => disc,
                };
                if disc.w >= self.least - ROUNDED {
                    continue;
                }
                let corner = self.resolve_2d_corner(disc)?;
                if matches!(corner, CornerResolution::Wide { .. }) {
                    continue;
                }
                let verdict = match self.seen.of_disc(&disc) {
                    Some(v) => v,
                    None => self.judge_track(corner)?.verdict,
                };
                worst = worst.or_worse(verdict);
                if matches!(worst, Verdict::Wall { .. }) {
                    return Ok(worst);
                }
                break;
            }
        }
        Ok(worst)
    }

    /// Ends a downward track at the contact plane if a foot stands there, and says whether one does
    ///
    /// A foot that leans by a hundredth of a degree closes to nothing below that plane, but it rests on
    /// the bed all the same. A sharp edge or a round side is not that wide yet where it touches the bed
    fn stand(&mut self, down: &mut Vec<Disc>) -> Result<bool, ShapeError> {
        let mut held = [None; 2];
        for (disc, height) in held.iter_mut().zip([TOUCH, 2.0 * TOUCH]) {
            // from high to low
            let below = down.partition_point(|d| d.s > height);
            if below == 0 || below == down.len() {
                return Ok(false);
            }
            let (high, low) = (down[below - 1], down[below]);
            let guess = low.c + (high.c - low.c) * ((height - low.s) / (high.s - low.s));
            let Seat::Held(found) = Seat::from(self.disc(guess, height)?) else {
                return Ok(false);
            };
            *disc = Some((below, found));
        }
        let [Some((below, contact)), Some((_, above))] = held else {
            return Ok(false);
        };
        // what is left on the bed if the sides go on down as they do above it
        let foot = 2.0 * contact.w - above.w;
        if foot <= V_NECK_MAX_WIDTH * self.least {
            return Ok(false);
        }
        down.truncate(below);
        down.push(contact);
        Ok(true)
    }

    fn build_and_classify(&mut self, first: Disc) -> Result<(Judged, Vec<Disc>), ShapeError> {
        let (mut up_discs, mut up_end) = self.follow(first, 1.0)?;
        let (mut down_discs, mut down_end) = self.follow(first, -1.0)?;

        let mut excused = Vec::new();

        // if a vertical track starting in an unbroken region walks into a sharp >= OPENS 2D
        // breakout corner (e.g. a horizontal bore breaking out of a wall partway down), trim the
        // branch at the first height where the 2D corner opens into wide material (`End::Opens`)
        for (branch, end) in [
            (&mut up_discs, &mut up_end),
            (&mut down_discs, &mut down_end),
        ] {
            if branch.len() >= 2
                && let Some((min_idx, min_d)) = branch
                    .iter()
                    .enumerate()
                    .skip(1)
                    .min_by(|a, b| a.1.w.total_cmp(&b.1.w))
                && min_d.w < first.w - 1e-4
                && let CornerResolution::Wide { run, .. } = self.resolve_2d_corner(*min_d)?
            {
                let (mut lo, mut hi) = (0usize, min_idx);
                while lo + 1 < hi {
                    let mid = (lo + hi) / 2;
                    if matches!(
                        self.resolve_2d_corner(branch[mid])?,
                        CornerResolution::Wide { .. }
                    ) {
                        hi = mid;
                    } else {
                        lo = mid;
                    }
                }
                let mut discs = branch.split_off(lo + 1);
                if discs.len() > 1 && discs[0].s > discs[1].s {
                    discs.reverse();
                }
                excused.push(Excused { discs, run });
                *end = End::Opens;
            }
        }

        // reclassify a landing that is actually closing to zero into air ahead (e.g. a saddle)
        for (all, end) in [
            (&mut up_discs, &mut up_end),
            (&mut down_discs, &mut down_end),
        ] {
            if *end == End::Lands && all.len() > 1 {
                let d = all[all.len() - 1];
                let p = all[all.len() - 2];
                let h = d.s - p.s;
                let inv = 1.0 / h.abs().max(1e-12);
                let rate = (p.w - d.w) * inv;
                let ahead = (d.w / rate.max(1e-9)).min(SLIVER) + 1e-3;
                if d.s + h.signum() * ahead > self.floor
                    && (d.w < VANISHES || d.w <= SLIVER * rate)
                    && !self.inside(d.c + (d.c - p.c) * (inv * ahead), d.s + h.signum() * ahead)
                {
                    *end = End::Vanishes;
                }
            }
        }

        // only a downward track can end on the bed. The last step into air can
        // leave the final disc just above the contact plane
        let is_at_bed = self.is_level && down_discs.last().is_some_and(|d| d.s <= TOUCH + 2e-5);
        let on_bed = is_at_bed
            && match down_end {
                // below the contact plane a foot that leans is still narrower than it is
                End::Cap(_) | End::Opens | End::Lands => {
                    self.stand(&mut down_discs)?;
                    true
                }
                End::Vanishes => self.stand(&mut down_discs)?,
                End::Arrives | End::Unknown => false,
            };
        if on_bed {
            down_end = End::Lands;
        }

        let mut whole: Vec<Disc> = down_discs
            .iter()
            .rev()
            .chain(up_discs.iter().skip(1))
            .copied()
            .collect();

        // ensure exact samples at one layer inside air ends and at `HALF_LAYER` on the bed
        if whole.len() >= 2 && up_end != End::Unknown && down_end != End::Unknown {
            let low = whole[0].s;
            let high = whole[whole.len() - 1].s;
            let mut targets = Vec::new();
            if up_end.is_air() && high - low >= SKIN {
                targets.push(high - SKIN);
            }
            if down_end.is_air() && high - low >= SKIN {
                targets.push(low + SKIN);
            }
            if on_bed && low < HALF_LAYER && high > HALF_LAYER {
                targets.push(HALF_LAYER);
            }
            for target in targets {
                if !whole.iter().any(|d| (d.s - target).abs() < 5e-4) {
                    let idx = whole.partition_point(|d| d.s < target);
                    if idx > 0 && idx < whole.len() {
                        let (a, b) = (whole[idx - 1], whole[idx]);
                        let f = ((target - a.s) / (b.s - a.s)).clamp(0.0, 1.0);
                        let guess = a.c + (b.c - a.c) * f;
                        if let DiscOutcome::Held {
                            disc: exact,
                            is_floor: false,
                        } = self.disc(guess, target)?
                        {
                            whole.insert(idx, exact);
                        }
                    }
                }
            }
        }

        let least = self.least;
        let profile = Profile {
            discs: &whole,
            down: down_end,
            up: up_end,
            start: first,
            on_bed,
        };
        let verdict = profile.classify(least, |discs| {
            let mut max_reach = 0.0_f64;
            let mut saw_any = false;
            let mut last_s = f64::NEG_INFINITY;
            for d in discs.iter().filter(|d| d.w < least - 1e-6) {
                if (d.s - last_s).abs() < 1e-6 {
                    continue;
                }
                last_s = d.s;
                match self.rib_reach_at(d)? {
                    Some(r) if r < LONGEST_RIB => {
                        saw_any = true;
                        max_reach = max_reach.max(r);
                    }
                    _ => return Ok(None),
                }
            }
            Ok(saw_any.then_some(max_reach))
        })?;
        Ok((Judged { verdict, excused }, whole))
    }
}

/// How far a corner opens between its sides, by distance along the boundary
enum Opening {
    Wide { u: f64, mid: V2 },
    Peak { u: f64, mid: V2 },
}

/// The two chains of edges that lead away from a sharp apex
struct CornerSides {
    left: Vec<V2>,
    right: Vec<V2>,
}

impl CornerSides {
    fn middle(&self, u: f64) -> V2 {
        (point_along_chain(&self.left, u) + point_along_chain(&self.right, u)) * 0.5
    }

    /// Looks for a wide disc or the best place to settle one before tracing the whole tip
    fn opening(
        &self,
        first: Disc,
        least: f64,
        u_max: f64,
        mut width_at: impl FnMut(V2) -> Option<f64>,
    ) -> Result<Option<Opening>, ShapeError> {
        let limit = chain_arc_length(&self.left)
            .min(chain_arc_length(&self.right))
            .min(u_max);
        let start = self.left[0].distance_to(first.c);
        if limit <= start * 0.5 {
            return Ok(None);
        }
        let mut u = start.max(0.02).min(limit);
        let mut peak = None;
        let mut widest = 0.0;
        let mut prev = first.w;
        for _ in 0..2048 {
            check_budget()?;
            let mid = self.middle(u);
            if let Some(w) = width_at(mid).filter(|w| w.is_finite()) {
                if w >= least {
                    return Ok(Some(Opening::Wide { u, mid }));
                }
                if w > widest {
                    peak = Some(Opening::Peak { u, mid });
                    widest = w;
                }
                if u > start + 0.05 && w <= prev + 1e-4 {
                    break;
                }
                prev = prev.max(w);
            }
            if u >= limit {
                break;
            }
            u = (u + (0.5 * prev).clamp(0.02, 0.5)).min(limit);
        }
        Ok(peak)
    }

    /// Measures from the apex, including the part of the tip before the first held disc
    fn tip_run(
        &self,
        least: f64,
        end: f64,
        center: V2,
        mut width_at: impl FnMut(V2) -> Option<f64>,
    ) -> Result<Option<f64>, ShapeError> {
        // the wide disc can settle beyond the last midpoint between the two sides
        let last = self.middle(end);
        let extra = last.distance_to(center);
        let length = end + extra;
        let step = (0.1 * least).clamp(0.02, 0.05);
        let mut curve = vec![(0.0, 0.0)];
        let mut prev = self.middle(0.0);
        let mut run = 0.0;
        for i in 1..=2048 {
            check_budget()?;
            let u = (f64::from(i) * step).min(length);
            let mid = if u <= end {
                self.middle(u)
            } else {
                last + (center - last) * ((u - end) / extra)
            };
            let Some(w) = width_at(mid).filter(|w| w.is_finite()) else {
                break;
            };
            let distance = prev.distance_to(mid);
            if w >= least {
                // stop at the limit so a step past 4 mm cannot turn a tip into a blade
                let before = curve.last().unwrap().1;
                run += distance * (least - before) / (w - before);
                curve.push((run, least));
                return Ok(is_tip(&curve, least, true).then_some(run));
            }
            run += distance;
            curve.push((run, w));
            if u >= length || run > least / OPENS {
                break;
            }
            prev = mid;
        }
        Ok(None)
    }
}

/// The place up to `hi` where a function with one hill is highest, by golden section
fn highest(of: impl Fn(f64) -> f64, mut hi: f64, tol: f64, most_cuts: usize) -> f64 {
    const LONG: f64 = 0.618_033_988_749_894_9;
    const SHORT: f64 = 0.381_966_011_250_105_1;
    let mut lo = 0.0;
    let (mut m, mut n) = (hi * SHORT, hi * LONG);
    let (mut at_m, mut at_n) = (of(m), of(n));
    for _ in 0..most_cuts {
        if hi - lo <= tol {
            break;
        }
        if at_m >= at_n {
            hi = n;
            (n, at_n) = (m, at_m);
            m = lo + (hi - lo) * SHORT;
            at_m = of(m);
        } else {
            lo = m;
            (m, at_m) = (n, at_n);
            n = lo + (hi - lo) * LONG;
            at_n = of(n);
        }
    }
    0.5 * (lo + hi)
}

/// Distinguishes a sideways opening (`End::Opens`) from a solid join (`End::Lands`) across a
/// sudden width jump: if every contact of `d` remains on the boundary in the next cut (allowing for
/// each segment's own exact horizontal drift `v_q * step`) while the center stays inside, no
/// new solid joined and the stroke opened sideways
fn classify_jump(segs: &[Seg], next_segs: &[Seg], d: Disc, step: f64, next_inside: bool) -> End {
    let limit_sq = (0.51 * d.w + 1e-7) * (0.51 * d.w + 1e-7);
    let held = segs
        .iter()
        .filter_map(|g| {
            let q = near(d.c, g.a, g.b);
            let diff = d.c - q;
            if diff.dot(diff) > limit_sq {
                return None;
            }
            let e = g.b - g.a;
            let l = e.len();
            let t = if l > 0.0 { (q - g.a).len() / l } else { 0.0 };
            let v_q = g.va + (g.vb - g.va) * t;
            Some((q, q + v_q * step))
        })
        .all(|(q, q_next)| {
            // at a landing the edge of a sloping plate can run far along the stroke in
            // one step. A boundary there no longer holds this disc
            let tolerance = 8.0 * step.abs();
            radius(next_segs, q) <= tolerance
                || (d.c.distance_to(q_next) <= 0.51 * d.w + tolerance
                    && radius(next_segs, q_next) <= tolerance)
        });
    if next_inside && held {
        End::Opens
    } else {
        End::Lands
    }
}

/// Collects the boundary that leaves an apex vertex in direction `away`, up to arc length `u_max`
fn collect_chain_away(
    segs: &[Seg],
    lookup: impl Fn(Triangle) -> Option<usize>,
    start_idx: usize,
    walk_prev: bool,
    away: V2,
    u_max: f64,
) -> Chain {
    let mut pts = Vec::new();
    let mut faces = Vec::new();
    let mut cur = start_idx;
    let first_pt = if walk_prev { segs[cur].b } else { segs[cur].a };
    pts.push(first_pt);
    let mut arc = 0.0;
    let mut is_cut_off = false;
    for _ in 0..2048 {
        let seg = segs[cur];
        let (from, to) = if walk_prev {
            (seg.b, seg.a)
        } else {
            (seg.a, seg.b)
        };
        let d = to - from;
        let l = d.len();
        if l > VANISHES && (d * (1.0 / l)).dot(away) < -0.1 {
            break;
        }
        pts.push(to);
        faces.push(seg.face);
        arc += l;
        if arc >= u_max {
            break;
        }
        let next_face = if walk_prev {
            seg.prev_face
        } else {
            seg.next_face
        };
        let Some(next) = lookup(next_face) else {
            is_cut_off = true;
            break;
        };
        if next == start_idx {
            break;
        }
        cur = next;
    }
    Chain {
        points: pts,
        faces,
        is_cut_off,
    }
}

fn chain_arc_length(pts: &[V2]) -> f64 {
    pts.windows(2).map(|w| w[0].distance_to(w[1])).sum()
}

fn point_along_chain(pts: &[V2], mut dist: f64) -> V2 {
    for w in pts.windows(2) {
        let l = w[0].distance_to(w[1]);
        if dist <= l || l <= 1e-12 {
            let t = if l > 1e-12 {
                (dist / l).clamp(0.0, 1.0)
            } else {
                0.0
            };
            return w[0] + (w[1] - w[0]) * t;
        }
        dist -= l;
    }
    *pts.last().unwrap()
}

/// Whether the track got narrower down to nothing, so that a wider disc after it is on another strand
fn has_closed(discs: &[Disc]) -> bool {
    matches!(discs, [.., before, last] if last.w < VANISHES && last.w < before.w)
}

/// Whether the track is closing directly to zero at its last disc `d`
fn is_vanishing(out: &[Disc], d: Disc) -> bool {
    if d.w < VANISHES {
        return true;
    }
    if out.len() < 2 {
        return false;
    }
    let p = out[out.len() - 2];
    let ds = (d.s - p.s).abs();
    if ds <= 1e-12 {
        return false;
    }
    let rate = (p.w - d.w) / ds;
    rate > 0.0 && d.w <= SLIVER * rate
}

#[cfg(test)]
mod tests {
    use feruscad_kernel::{BoxPosition, block};

    use super::super::TrackLimits;
    use super::*;

    /// A wall of 0.4 mm, 20 mm long and tall
    fn wall() -> Solid {
        block(v3(0.4, 20.0, 20.0), BoxPosition::Corner(ORIGIN)).unwrap()
    }

    fn within(solid: &Solid, max_tracks: usize) -> Piece<'_> {
        let limits = TrackLimits {
            max_tracks,
            ..TrackLimits::default()
        };
        Piece::of(solid, limits)
    }

    fn width_of(verdict: Verdict) -> Option<f64> {
        match verdict {
            Verdict::Wall { w, .. } => Some(w),
            _ => None,
        }
    }

    #[test]
    fn a_start_that_no_disc_settles_at_is_unknown_and_never_wide() {
        for outcome in [DiscOutcome::Outside, DiscOutcome::Unresolved] {
            assert!(matches!(Seat::from(outcome), Seat::Lost));
        }
        let solid = wall();
        let piece = within(&solid, 100);
        let mut tracks = Tracks::of(&piece);
        let follow = tracks.along(Direction::Z, 0.5, f64::NEG_INFINITY).unwrap();
        assert_eq!(follow.judge(Seat::Lost).unwrap().verdict, Verdict::Unknown);
        let face = solid.triangles().next().unwrap();
        let start = |at, heights| ThinStart {
            width: 0.4,
            at,
            heights,
            origin: ThinOrigin::Section { face },
        };
        // far from all material
        let lost = start(v3(100.0, 10.0, 10.0), [0.0, 20.0]);
        assert_eq!(follow.verdict_start(&lost).unwrap(), Verdict::Unknown);
        // the same start with the wall around it
        let held = start(v3(0.2, 10.0, 10.0), [0.0, 20.0]);
        let width = width_of(follow.verdict_start(&held).unwrap()).unwrap();
        assert!((width - 0.4).abs() < 1e-6, "{width}");
    }

    #[test]
    fn a_lost_place_on_an_excused_track_is_unknown() {
        let solid = wall();
        let limits = TrackLimits {
            max_settles: 0,
            ..TrackLimits::default()
        };
        let piece = Piece::of(&solid, limits);
        let mut tracks = Tracks::of(&piece);
        let follow = tracks.along(Direction::Z, 0.5, f64::NEG_INFINITY).unwrap();
        let (c, s) = follow.in_frame(v3(0.2, 10.0, 5.0));
        let first = Disc {
            c,
            s,
            w: 0.4,
            along: v2(0.0, 1.0),
            contacts: [0, 1],
            enclosed: false,
        };
        let part = Excused {
            discs: vec![
                first,
                Disc {
                    s: s + 1.0,
                    ..first
                },
            ],
            run: 1.0,
        };
        assert_eq!(follow.free_places(&part).unwrap(), Verdict::Unknown);
    }

    #[test]
    fn an_expired_budget_stops_the_first_move_of_a_disc() {
        use feruscad_kernel::{Budget, Limit};
        use std::time::Duration;

        let solid = wall();
        let piece = within(&solid, 100);
        let mut tracks = Tracks::of(&piece);
        let follow = tracks.along(Direction::Z, 0.5, f64::NEG_INFINITY).unwrap();
        let (c, s) = follow.in_frame(v3(0.1, 10.0, 5.0));
        follow.load(c, s, 0.25);
        let mut segs = Vec::new();
        follow.cut_into(s, &mut segs);
        let budget = Budget {
            time: Some(Duration::ZERO),
            ..Budget::default()
        };
        let result = budget.run(|| {
            // check inside the closure because run also checks after the last move
            let moved = follow.climb((c, 0.1), s, CRITICAL, &mut segs, &mut Vec::new());
            assert!(moved.is_err_and(|e| e.is_over_budget()));
        });
        assert_eq!(result, Err(Limit::Time));
    }

    #[test]
    fn an_expired_budget_stops_the_measure_of_a_rib() {
        use feruscad_kernel::{Budget, Limit};
        use std::time::Duration;

        let solid = wall();
        let piece = within(&solid, 100);
        let mut tracks = Tracks::of(&piece);
        let follow = tracks.along(Direction::Z, 0.5, f64::NEG_INFINITY).unwrap();
        let (c, s) = follow.in_frame(v3(0.2, 10.0, 5.0));
        let Seat::Held(disc) = Seat::from(follow.disc(c, s).unwrap()) else {
            panic!("expected a held disc")
        };
        // no end of the wall is near
        assert_eq!(follow.rib_reach_at(&disc).unwrap(), None);
        let budget = Budget {
            time: Some(Duration::ZERO),
            ..Budget::default()
        };
        let result = budget.run(|| {
            let measured = follow.rib_reach_at(&disc);
            assert!(measured.is_err_and(|e| e.is_over_budget()));
        });
        assert_eq!(result, Err(Limit::Time));
    }

    #[test]
    fn only_a_track_that_narrows_to_nothing_has_closed() {
        let disc = |s, w| Disc {
            s,
            c: v2(0.0, 0.0),
            w,
            along: v2(1.0, 0.0),
            contacts: [0, 1],
            enclosed: false,
        };
        assert!(has_closed(&[disc(0.0, 0.01), disc(0.1, 0.0001)]));
        assert!(!has_closed(&[disc(0.0, 0.01), disc(0.1, 0.005)]));
        // it begins at its sharp end
        assert!(!has_closed(&[disc(0.0, 0.0001), disc(0.1, 0.001)]));
        assert!(!has_closed(&[disc(0.0, 0.0001)]));
    }

    #[test]
    fn cuts_along_all_normals_share_the_tracks_of_a_piece() {
        let solid = wall();
        let middle = v3(0.2, 10.0, 10.0);
        let leaning = Direction::new(v3(0.0, 0.3, 1.0)).unwrap();
        let widths = |max_tracks| {
            let piece = within(&solid, max_tracks);
            let mut tracks = Tracks::of(&piece);
            [Direction::Z, leaning, Direction::Z].map(|normal| {
                let follow = tracks.along(normal, 0.5, f64::NEG_INFINITY).unwrap();
                let told = follow.verdict_cut(middle).unwrap();
                width_of(told.verdict).map(|w| (w * 1e6).round() / 1e6)
            })
        };
        // the first cut takes the only track, and what it found stays known
        assert_eq!(widths(1), [Some(0.4), None, Some(0.4)]);
        assert_eq!(widths(2), [Some(0.4); 3]);
    }

    #[test]
    fn a_corner_track_spends_one_track_only_on_a_cache_miss() {
        use crate::checks::tests::prism;

        let solid = prism(&[(0.0, 0.0), (20.0, -1.5), (20.0, 1.5)], 10.0);
        for (limit, expected) in [(0, Verdict::Unknown), (1, Verdict::Wide)] {
            let piece = within(&solid, limit);
            let mut tracks = Tracks::of(&piece);
            let follow = tracks.along(Direction::Z, 0.5, f64::NEG_INFINITY).unwrap();
            let (c, s) = follow.in_frame(v3(1.0, 0.0, 5.0));
            let Seat::Held(first) = Seat::from(follow.disc(c, s).unwrap()) else {
                panic!("expected a held disc")
            };
            assert_eq!(follow.judge_settled(first).unwrap().verdict, expected);
            assert!(!piece.effort.track());
            assert_eq!(follow.judge_settled(first).unwrap().verdict, expected);
        }
    }
}
