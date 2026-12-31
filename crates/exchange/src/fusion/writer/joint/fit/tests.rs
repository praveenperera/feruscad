use super::*;
use crate::fusion::writer::joint::Stands;

const X: V3 = v3(1.0, 0.0, 0.0);
const Y: V3 = v3(0.0, 1.0, 0.0);
const Z: V3 = v3(0.0, 0.0, 1.0);

/// A frame at a place with its x and z
fn at([x, z]: [V3; 2], place: V3) -> Placement {
    let own = turn([x, z.cross(x), z]).unwrap();
    own.then(Placement::shift(place).unwrap())
}

/// Two frames that a size of 17 mm keeps apart along z of the second one
fn apart(
    kind: JointKind,
    frames: [Placement; 2],
    degrees: f64,
) -> (Recipe, Result<Joint<Formula>>) {
    let mut recipe = Recipe::default();
    let gap = Formula::amount(17.0, Kind::Length).unwrap();
    let gap = Formula::Size(recipe.add_size("gap", gap).unwrap());
    let sides = Sides {
        kind,
        frames,
        angle: angle(degrees).unwrap(),
        shift: [
            Shift::default(),
            Shift::fixed(3.0).unwrap(),
            Shift::of(gap).unwrap(),
        ],
    };
    let joint = fitted(&sides, &recipe);
    (recipe, joint)
}

/// The sizes of a joint as numbers
fn numbers(recipe: &Recipe, joint: &Joint<Formula>) -> Joint<f64> {
    let value = |slot: super::super::Slot, own: &Formula| {
        let own = recipe.stated(own.clone(), slot.role.kind())?;
        Ok(rounded(own.value()))
    };
    joint.try_map(value).unwrap()
}

fn origin(up: Along, is_flipped: bool, turn: f64, shift: [f64; 3]) -> Frame<f64> {
    Frame::Origin(Origin {
        up,
        is_flipped,
        turn,
        shift,
    })
}

#[test]
fn frames_that_stand_like_their_components_name_no_axes() {
    let second = at([X, Z], v3(1.0, 2.0, 3.0));
    for kind in [JointKind::Rigid, JointKind::Revolute, JointKind::Planar] {
        let (recipe, joint) = apart(kind, [Placement::STILL, second], 30.0);
        let joint = numbers(&recipe, &joint.unwrap());
        assert_eq!(joint.freedom.kind(), kind);
        assert_eq!(
            joint.frames,
            [Frame::Plain, origin(Along::Z, false, 0.0, [1.0, 2.0, 3.0]),]
        );
        assert_eq!(
            (joint.tilt, joint.angle, joint.shift),
            (None, 30.0, [0.0, 3.0, 17.0])
        );
    }
}

/// The offsets count along the axes of the frame, and not along those of the component
#[test]
fn an_axis_along_a_side_of_the_component_is_named() {
    let first = at([Y, X], v3(1.0, 2.0, 3.0));
    let second = at([Z, Y], v3(4.0, 5.0, 6.0));
    let (recipe, joint) = apart(JointKind::Revolute, [first, second], 0.0);
    let joint = numbers(&recipe, &joint.unwrap());
    assert_eq!(
        joint.frames,
        [
            origin(Along::X, false, 0.0, [2.0, 3.0, 1.0]),
            origin(Along::Y, false, -90.0, [6.0, 4.0, 5.0]),
        ]
    );
}

/// The y of these frames is the only axis that both components have too
fn askew() -> [Placement; 2] {
    let axes = [v3(0.6, -0.8, 0.0), v3(-0.8, -0.6, 0.0)];
    [at(axes, v3(5.0, 0.0, 0.0)), at(axes, v3(0.0, 0.0, 0.0))]
}

#[test]
fn a_held_joint_takes_the_axis_that_its_components_have() {
    for (kind, freedom) in [
        (JointKind::Rigid, Freedom::Rigid),
        (JointKind::Slider, Freedom::Slider(Along::X)),
    ] {
        let (recipe, joint) = apart(kind, askew(), 0.0);
        let joint = numbers(&recipe, &joint.unwrap());
        assert_eq!(joint.freedom, freedom);
        assert_eq!((joint.tilt, joint.angle), (None, 0.0));
        // z, x and y of the source
        assert_eq!(joint.shift, [17.0, 0.0, 3.0]);
        let turn = rounded(trig::atan2(-0.6, -0.8).to_degrees());
        assert_eq!(
            joint.frames,
            [
                origin(Along::Z, false, turn, [-4.0, 3.0, 0.0]),
                origin(Along::Z, false, turn, [0.0; 3]),
            ]
        );
    }
}

#[test]
fn an_axis_that_a_component_lacks_is_refused() {
    let leaning = at([Y, v3(0.8, 0.0, 0.6)], v3(0.0, 0.0, 0.0));
    for (kind, frames) in [
        (JointKind::Revolute, askew()),
        (JointKind::Cylindrical, askew()),
        (JointKind::Planar, askew()),
        (JointKind::Revolute, [leaning, Placement::STILL]),
    ] {
        let (_, joint) = apart(kind, frames, 0.0);
        let why = joint.unwrap_err().to_string();
        assert!(why.contains(&format!("this {kind} joint")), "{why}");
    }
}

/// A frame is only turned over against the other one, because a joint stays the same when both are
#[test]
fn only_opposite_axes_turn_a_frame_over() {
    let down = at([X, Z * -1.0], v3(1.0, 2.0, 3.0));
    let (recipe, joint) = apart(JointKind::Revolute, [down, down], 30.0);
    let joint = numbers(&recipe, &joint.unwrap());
    assert_eq!(
        joint.frames,
        [origin(Along::Z, false, 0.0, [1.0, 2.0, 3.0]); 2]
    );
    assert_eq!((joint.angle, joint.shift), (-30.0, [0.0, -3.0, -17.0]));

    let (recipe, joint) = apart(JointKind::Revolute, [down, Placement::STILL], 30.0);
    let joint = numbers(&recipe, &joint.unwrap());
    assert_eq!(
        joint.frames,
        [origin(Along::Z, true, 0.0, [1.0, -2.0, -3.0]), Frame::Plain,]
    );
    assert_eq!((joint.angle, joint.shift), (30.0, [0.0, 3.0, 17.0]));
}

#[test]
fn a_rigid_joint_without_a_common_axis_tilts_and_follows_its_size() {
    let leaning = |degrees: f64| {
        let own = Affine::turn_x(degrees)
            .then(Affine::turn_z(25.0))
            .then(Affine::turn_x(-70.0))
            .then(Affine::shift(v3(4.0, -5.0, 6.0)));
        Placement::new(own).unwrap()
    };
    let frames = [leaning(20.0), leaning(-35.0)];
    let (recipe, joint) = apart(JointKind::Rigid, frames, 40.0);
    let joint = joint.unwrap();
    let now = numbers(&recipe, &joint);
    let tilt = now.tilt.unwrap();
    assert!((1.0..179.0).contains(&tilt), "{tilt}");
    assert_eq!((now.angle, now.shift), (0.0, [0.0; 3]));
    let [Frame::Origin(first), Frame::Origin(second)] = &joint.frames else {
        panic!("{joint:?}");
    };
    for (own, is_driven) in [(first, false), (second, true)] {
        assert_eq!((own.up, own.is_flipped), (Along::Z, false));
        assert!(own.turn.is_fixed());
        let is_moved = own.shift.iter().any(|size| !size.is_fixed());
        assert_eq!(is_moved, is_driven);
    }

    // the same way as the source for another gap
    let edited = joint.try_map(|slot, own| {
        let value = own.value(&|_| (23.0, Kind::Length))?.0;
        assert_eq!(own.value(&|_| (23.0, Kind::Length))?.1, slot.role.kind());
        Ok(value)
    });
    let Stands { first, .. } = edited.unwrap().stands().unwrap();
    let wanted = Affine::turn_z(40.0).then(Affine::shift(v3(0.0, 3.0, 23.0)));
    let wanted = frames[0]
        .inverse()
        .then(Placement::new(wanted).unwrap())
        .then(frames[1]);
    let [found, wanted] = [first, wanted].map(|own| own.map().columns());
    for (found, wanted) in found.into_iter().zip(wanted) {
        assert!((found - wanted).len() < 1e-6, "{found:?} and {wanted:?}");
    }
}
