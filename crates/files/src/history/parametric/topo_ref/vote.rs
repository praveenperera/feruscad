//! Which piece of a face or an edge is the one that was captured

use std::num::NonZeroU32;

use feruscad_kernel::V3;

use super::{EdgeFingerprint, FaceFingerprint, Group, SurfaceKind, balance};

/// Places closer than this, as a share of the size of the piece, count as one
const SLACK: f64 = 0.05;

/// The nearest piece has to be nearer than this share of the way to the next one
const CLEARLY: f64 = 0.5;

/// The cosine of 1 degree, up to which flat faces and edges run the same way
const SAME_WAY: f64 = 0.999_847_7;

/// The cosine of 60 degrees. The mean direction of a round face moves when its borders do
const SAME_SIDE: f64 = 0.5;

/// What a piece looks like
pub(super) trait Seen: Copy {
    fn center(&self) -> V3;
    /// Its area or length
    fn weight(&self) -> f64;
    /// How wide it is, roughly
    fn size(&self) -> f64;
    fn radius(&self) -> Option<f64>;
    fn group(&self) -> &Group;
    fn among(self, group: Group) -> Self;
    /// Whether it has the shape and the direction of the other one
    fn is_like(&self, other: &Self) -> bool;
}

fn cosine_at_least(least: f64, a: Option<V3>, b: Option<V3>, sign: impl Fn(f64) -> f64) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => sign(a.dot(b)) >= least,
        // a round face that closes to a ring has no direction any more
        (None, _) | (_, None) => true,
    }
}

impl Seen for FaceFingerprint {
    fn center(&self) -> V3 {
        self.center
    }

    fn weight(&self) -> f64 {
        self.area
    }

    fn size(&self) -> f64 {
        self.area.sqrt()
    }

    fn radius(&self) -> Option<f64> {
        self.radius
    }

    fn group(&self) -> &Group {
        &self.group
    }

    fn among(self, group: Group) -> Self {
        Self { group, ..self }
    }

    fn is_like(&self, other: &Self) -> bool {
        let least = match self.kind {
            SurfaceKind::Flat => SAME_WAY,
            SurfaceKind::Cylinder
            | SurfaceKind::Cone
            | SurfaceKind::Sphere
            | SurfaceKind::Torus
            | SurfaceKind::Turned
            | SurfaceKind::Free
            | SurfaceKind::Unknown => SAME_SIDE,
        };
        self.kind == other.kind
            && self.is_hollow == other.is_hollow
            && cosine_at_least(least, self.outward, other.outward, |own| own)
    }
}

impl Seen for EdgeFingerprint {
    fn center(&self) -> V3 {
        self.middle
    }

    fn weight(&self) -> f64 {
        self.length
    }

    fn size(&self) -> f64 {
        self.length
    }

    fn radius(&self) -> Option<f64> {
        self.radius
    }

    fn group(&self) -> &Group {
        &self.group
    }

    fn among(self, group: Group) -> Self {
        Self { group, ..self }
    }

    fn is_like(&self, other: &Self) -> bool {
        self.kind == other.kind && cosine_at_least(SAME_WAY, self.along, other.along, f64::abs)
    }
}

fn count(own: usize) -> NonZeroU32 {
    let own = u32::try_from(own).unwrap_or(u32::MAX);
    NonZeroU32::new(own).unwrap_or(NonZeroU32::MIN)
}

impl Group {
    /// Of a piece without others
    pub(super) fn alone(middle: V3) -> Self {
        Self {
            pieces: NonZeroU32::MIN,
            alike: NonZeroU32::MIN,
            middle,
        }
    }

    pub(super) fn of<S: Seen>(all: &[S], own: &S) -> Self {
        let alike: Vec<&S> = all.iter().filter(|other| own.is_like(other)).collect();
        Self {
            pieces: count(all.len()),
            alike: count(alike.len()),
            middle: middle_of(&alike),
        }
    }
}

fn middle_of<S: Seen>(all: &[&S]) -> V3 {
    balance(all.iter().map(|own| (own.center(), own.weight()))).0
}

/// What shape and place say about the pieces of a name
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Vote {
    /// There is one piece, as there was
    Only,
    /// This one of several
    For(usize),
    /// Any of these
    Tie(Vec<usize>),
    /// None of them
    Gone,
}

/// The nearest one, when it is clearly nearer than all others
fn clear_winner(distances: &[f64], slack: f64) -> Option<usize> {
    let mut order: Vec<usize> = (0..distances.len()).collect();
    order.sort_by(|&a, &b| distances[a].total_cmp(&distances[b]));
    let [first, second, ..] = order[..] else {
        return order.first().copied();
    };
    let (near, far) = (distances[first], distances[second]);
    (near <= CLEARLY * far && far - near > slack).then_some(first)
}

/// The only one of these that is where it was
fn in_place(distances: &[f64], slack: f64) -> Option<usize> {
    clear_winner(distances, slack).filter(|&own| distances[own] <= slack)
}

/// Whether the radius speaks for another piece, as for the two walls of a stepped hole
fn has_other_radius<S: Seen>(was: &S, now: &[&S], own: usize) -> bool {
    let Some(was) = was.radius() else {
        return false;
    };
    let off = |own: &S| own.radius().map_or(f64::INFINITY, |own| (own - was).abs());
    let nearest = now.iter().map(|own| off(own)).fold(f64::INFINITY, f64::min);
    off(now[own]) > nearest + SLACK * was
}

/// Which of the pieces is the one that was captured
///
/// The place in the world and the place among the pieces both have to speak for it. A piece that
/// moved together with all others is known by the place among them alone, unless another one is where
/// it was
pub(super) fn vote<S: Seen>(was: Option<&S>, now: &[S]) -> Vote {
    let all = || Vote::Tie((0..now.len()).collect());
    let Some(was) = was else {
        return if now.len() == 1 { Vote::Only } else { all() };
    };
    let pieces = was.group().pieces.get() as usize;
    if now.is_empty() {
        return Vote::Gone;
    }
    if now.len() == 1 && pieces == 1 {
        return Vote::Only;
    }
    let of: Vec<usize> = (0..now.len()).filter(|&i| was.is_like(&now[i])).collect();
    if of.is_empty() {
        return if now.len() < pieces {
            Vote::Gone
        } else {
            all()
        };
    }
    let alike: Vec<&S> = of.iter().map(|&i| &now[i]).collect();
    let slack = SLACK * was.size();
    let shift = was.group().middle - middle_of(&alike);
    let distances = |shift: V3| -> Vec<f64> {
        let places = alike.iter().map(|own| own.center() + shift);
        places.map(|own| own.distance_to(was.center())).collect()
    };
    let (world, among) = (distances(V3::default()), distances(shift));
    let stays = in_place(&world, slack);
    let count_was = was.group().alike.get() as usize;
    if of.len() < count_was {
        // A surviving sibling can move onto the old center. Without the rest of the
        // group there is no independent relative position to confirm its identity.
        return Vote::Gone;
    }
    if of.len() == 1 {
        return Vote::For(of[0]);
    }
    let tie = || Vote::Tie(of.clone());
    if of.len() == count_was
        && let Some(own) = in_place(&among, slack)
        && (alike[own].size() - was.size()).abs() <= slack
    {
        let is_contested = stays.is_some_and(|other| other != own);
        return if is_contested {
            tie()
        } else {
            Vote::For(of[own])
        };
    }
    match (clear_winner(&world, slack), clear_winner(&among, slack)) {
        (Some(own), Some(other)) if own == other && !has_other_radius(was, &alike, own) => {
            Vote::For(of[own])
        }
        _ => tie(),
    }
}
