//! Adversarial replay without the SDK or geometry engine

use super::*;

fn claim() -> Claim {
    let part = |name: &str, x| Part {
        name: name.into(),
        track: Track::Still {},
        vertices: vec![[x, 0., 0.], [x, 1., 0.], [x, 1., 1.], [x + 0.25, 0., 1.]],
        partition: Some(Partition {
            axis: 2,
            triangles: vec![[0, 1, 2], [0, 2, 3], [0, 3, 1], [1, 3, 2]],
            hulls: vec![vec![0, 2], vec![1, 3]],
        }),
    };
    Claim {
        range: [0., 1.],
        gap: 0.5,
        parts: vec![part("a", 0.), part("b", 4.)],
        segments: vec![],
    }
}

fn proof(claim: Claim) -> Certificate {
    let mut pairs = vec![];
    assert!(visit(&claim, |job| {
        let span = job.span(job.range, [1., 0., 0.]).unwrap();
        pairs.push(job.pair(vec![span]));
        true
    }));
    let c = Certificate { claim, pairs };
    assert!(verify(&c));
    c
}

#[test]
fn every_triangle_and_cartesian_pair_is_mandatory() {
    let c = proof(claim());
    assert_eq!(c.pairs.len(), 4);
    for i in 0..4 {
        let mut broken = c.clone();
        broken.pairs.remove(i);
        assert!(!verify(&broken));
    }
    let changes: [fn(&mut Partition); 5] = [
        |p| p.hulls[1].clear(),
        |p| p.hulls[0].push(1),
        |p| p.triangles[1][1] = usize::MAX,
        |p| p.axis = 3,
        |p| p.hulls[1][0] = usize::MAX,
    ];
    for edit in changes {
        let mut bad = c.clone();
        edit(bad.claim.parts[1].partition.as_mut().unwrap());
        assert!(!verify(&bad));
    }
}

#[test]
fn segment_boundaries_and_carried_positions_are_checked() {
    let mut path = claim();
    let segment = |range, ratio| Segment {
        range,
        tracks: vec![
            Track::Slide {
                direction: [1., 0., 0.],
                ratio,
            },
            Track::Still {},
        ],
    };
    path.segments = vec![segment([0., 0.5], 2.), segment([0.5, 1.], 1.)];
    let c = proof(path);
    assert_eq!(c.pairs.len(), 8);
    assert!(c.pairs[4].spans[0].separation < 1.51);
    for start in [0.49, 0.51, f64::NAN] {
        let mut bad = c.clone();
        bad.claim.segments[1].range[0] = start;
        assert!(!verify(&bad));
    }
    let mut bad = c.clone();
    bad.claim.segments[1] = segment([0.5, 1.], 3.);
    assert!(!verify(&bad));
    let mut bad = c;
    bad.claim.segments.pop();
    bad.pairs.truncate(4);
    assert!(!verify(&bad));
}

#[test]
fn support_and_proximity_are_both_required() {
    fn points(c: &mut Contact) -> &mut [Witness; 2] {
        let ContactWitness::Points(points) = &mut c.witnesses else {
            panic!("expected points")
        };
        points
    }
    let a = [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]];
    let b = [[0.5, 0.5, 0.25], [2., 0., 0.25], [0., 2., 0.25]];
    let c = Contact {
        surfaces: [vec![a], vec![b]],
        target_gap: 0.25,
        axis: 2,
        witnesses: ContactWitness::Points([
            Witness::new(0, [0.5, 0.25, 0.25], a),
            Witness::new(0, [1., 0., 0.], b),
        ]),
    };
    assert!(verify_contact(&c));
    let edits: [fn(&mut Contact); 8] = [
        |c| c.axis = 0,
        |c| c.surfaces[0][0][0][2] = 1.,
        |c| points(c)[1].triangle = usize::MAX,
        |c| points(c)[1].point[2] = 0.,
        |c| points(c)[0].weights = [0., 0.25, 0.25],
        |c| points(c)[0].weights = [0.5, 0.25, 0.25_f64.next_up()],
        |c| c.target_gap = 0.25_f64.next_down(),
        |c| c.target_gap = f64::NAN,
    ];
    for edit in edits {
        let mut bad = c.clone();
        edit(&mut bad);
        assert!(!verify_contact(&bad));
    }
}

#[test]
fn closure_uses_coordinates_and_balanced_edge_counts() {
    let mut c = claim();
    let part = &mut c.parts[0];
    part.vertices.push([-0., 0., 0.]);
    part.partition.as_mut().unwrap().triangles[0][0] = 4;
    let c = proof(c);
    let edits: [fn(&mut Partition); 4] = [
        |p| p.triangles[0].swap(1, 2),
        |p| p.triangles.push(p.triangles[0]),
        |p| p.triangles.push([0, 4, 1]),
        |p| p.triangles.push([1, 1, 1]),
    ];
    for edit in edits {
        let mut bad = c.clone();
        let p = bad.claim.parts[0].partition.as_mut().unwrap();
        edit(p);
        if p.triangles.len() == 5 {
            p.hulls[0].push(4);
        }
        assert!(!visit(&bad.claim, |_| true));
    }
}

#[test]
fn support_facets_must_intersect_on_the_same_plane() {
    let a = [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]];
    let b = [[1., 1., 0.], [3., 1., 0.], [1., 3., 0.]];
    let mut c = Contact {
        surfaces: [vec![a], vec![b, b.map(|[x, y, z]| [x + 5., y, z])]],
        axis: 2,
        target_gap: 0.,
        witnesses: ContactWitness::Facets([0, 0]),
    };
    assert!(verify_contact(&c));
    c.witnesses = ContactWitness::Facets([0, 1]);
    assert!(!verify_contact(&c));
    c.witnesses = ContactWitness::Facets([0, 0]);
    c.surfaces[1][0][0][0] = 1_f64.next_up();
    assert!(!verify_contact(&c));
    c.surfaces[1][0] = b.map(|[x, y, _]| [x, y, f64::from_bits(1)]);
    assert!(!verify_contact(&c));
    c.surfaces[1][0] = [[0., 0., 0.], [1., 1., 0.], [2., 2., 0.]];
    assert!(!verify_contact(&c));
}

#[test]
fn rounded_point_coordinates_cannot_hide_a_gap() {
    let a = [[0., 0., 0.], [1.3, 0., 0.], [0., 1., 0.]];
    let small = 1. / (1_u32 << 30) as f64;
    let p = Witness::new(0, [small, 1. - small, 0.], a);
    let b = [[p.point[0], 0., 0.1], [2., 0., 0.1], [2., 1., 0.1]];
    let mut c = Contact {
        surfaces: [vec![a], vec![b]],
        axis: 2,
        target_gap: 0.1,
        witnesses: ContactWitness::Points([p, Witness::new(0, [1., 0., 0.], b)]),
    };
    // the displayed coordinates align, but the exact product differs by a fraction of an ulp
    assert!(!verify_contact(&c));
    c.target_gap = 0.1_f64.next_up();
    assert!(verify_contact(&c));
}

#[test]
fn even_balanced_collinear_facets_are_invalid() {
    let mut c = claim();
    let part = &mut c.parts[0];
    part.vertices.push([0., 0.5, 0.]);
    let cover = part.partition.as_mut().unwrap();
    cover.triangles.extend([[0, 4, 1], [1, 4, 0]]);
    cover.hulls[0].extend([4, 5]);
    assert!(!visit(&c, |_| true));
}
