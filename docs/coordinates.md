# Points that know their frame

A part is modeled in its own coordinates, has another position in the assembled object, and prints in a third one. The same three
lengths can therefore mean three different points. Units do not catch a mix-up between them, but a type for the coordinate frame does.

| Type | Meaning |
| --- | --- |
| `PointIn<F>` | a point in the frame `F` |
| `VectorIn<F>` | a displacement between two points of `F`, without a position |
| `FrameMove<A, B>` | the rigid transform from the frame `A` to the frame `B`, with only rotation and translation |

| Frame | Meaning |
| --- | --- |
| `PartFrame` | where the part is modeled |
| `AssemblyFrame` | the assembled object, with each part in its position |
| `BedFrame` | the part in its print orientation, with its lowest point on z = 0 |

A part provides the transforms between its frames:

```rust
use feruscad::{Direction, Move, Part, PartFrame, PointIn, Solid, VectorIn, degrees, mm};

fn main() -> feruscad::Result<()> {
    // a lid modeled at the origin, placed on a box 40 mm tall, and printed upside down
    let shape = Solid::block(mm(60.0), mm(40.0), mm(4.0), (mm(0.0), mm(0.0), mm(2.0)))?;
    let lid = Part::new("lid", &shape)?
        .with_place((mm(0.0), mm(0.0), mm(40.0)))?
        .with_print(Move::turn(degrees(180.0), Direction::X))?;

    let screw = PointIn::<PartFrame>::new((mm(25.0), mm(15.0), mm(4.0)));
    let placed = lid.to_assembly_frame().apply_point(screw);
    assert_eq!(placed.point().z, mm(44.0));
    let laid = lid.to_bed_frame()?.apply_point(screw);
    assert!(laid.point().z.abs() < mm(1e-9));

    // a point is rotated and translated. A vector is only rotated, because it has no position
    let up = VectorIn::<PartFrame>::new((mm(0.0), mm(0.0), mm(1.0)));
    assert_eq!(lid.to_assembly_frame().apply_vector(up).into_raw().z, mm(1.0));
    assert_eq!(lid.to_bed_frame()?.apply_vector(up).into_raw().z, mm(-1.0));

    // the transform through the assembly frame equals the direct one
    let over = lid.to_assembly_frame().then(lid.assembly_to_bed_frame()?);
    assert!(over.apply_point(screw).distance_to(laid) < mm(1e-9));
    // and it can be inverted
    assert!(over.inverse().apply_point(laid).distance_to(screw) < mm(1e-9));
    Ok(())
}
```

## What does not compile

The screw is a point of the part, and the hole one of the assembled object. No distance is defined between them:

```rust,compile_fail,E0308
use feruscad::{AssemblyFrame, PartFrame, PointIn, mm};

let screw = PointIn::<PartFrame>::new((mm(25.0), mm(15.0), mm(4.0)));
let hole = PointIn::<AssemblyFrame>::new((mm(25.0), mm(15.0), mm(40.0)));
let gap = screw.distance_to(hole);
```

No difference is defined either:

```rust,compile_fail,E0277
use feruscad::{AssemblyFrame, PartFrame, PointIn, mm};

let screw = PointIn::<PartFrame>::new((mm(25.0), mm(15.0), mm(4.0)));
let hole = PointIn::<AssemblyFrame>::new((mm(25.0), mm(15.0), mm(40.0)));
let way = hole - screw;
```

Two transforms compose only if the first one ends in the frame that the second one starts from:

```rust,compile_fail,E0308
use feruscad::{Part, Point3, Solid, mm};

fn main() -> feruscad::Result<()> {
    let lid = Part::new("lid", &Solid::block(mm(60.0), mm(40.0), mm(4.0), Point3::ORIGIN)?)?;
    // both start from the part frame. The second one must be `lid.assembly_to_bed_frame()?`
    let both = lid.to_assembly_frame().then(lid.to_bed_frame()?);
    Ok(())
}
```

## Frames of your own

`PartFrame` is one type for all parts, so it does not distinguish the points of two different parts. Where they interact, define a separate frame for each
part. `for_part` uses it instead of `PartFrame`, and `FrameMove::new` makes a transform that is not derived from a part:

```rust
use feruscad::{AssemblyFrame, Frame, FrameMove, Part, Point3, PointIn, Solid, mm};

struct CarriageFrame;
struct RailFrame;
impl Frame for CarriageFrame {}
impl Frame for RailFrame {}

fn main() -> feruscad::Result<()> {
    let bar = Solid::block(mm(200.0), mm(10.0), mm(10.0), Point3::ORIGIN)?;
    let rail = Part::new("rail", &bar)?.with_place((mm(0.0), mm(0.0), mm(80.0)))?;
    let rail: FrameMove<RailFrame, AssemblyFrame> = rail.to_assembly_frame().for_part();

    // the carriage slides along the rail
    let slid = |by| FrameMove::<CarriageFrame, RailFrame>::new((by, mm(0.0), mm(5.0)));
    let tool = PointIn::<CarriageFrame>::new((mm(0.0), mm(12.0), mm(0.0)));
    let left = slid(mm(-60.0))?.then(rail).apply_point(tool);
    let right = slid(mm(60.0))?.then(rail).apply_point(tool);
    assert_eq!((right - left).len(), mm(120.0));
    Ok(())
}
```

`Assembly::to_assembly_frame` returns the transform of a part or a group by its name, including all enclosing groups.

## Reckoning in one frame

- `point - point` is a vector, and `point + vector` a point. Vectors can be added, negated with `-` and multiplied by a number
- `distance_to`, `len` and `components` return lengths, and `dot` an area
- `cross` returns a vector of areas, `VectorIn<F, Area>`. It cannot be added to a point by mistake, and it rotates with its frame like the
  others

## In and out

- `PointIn::<F>::new` and `VectorIn::<F>::new` take a point or three lengths. You declare the frame, and nothing can verify that. Do
  it once, where the value is known, and use transforms from there on
- `into_raw` returns the plain `Point3` or `Move`, for calls such as `Solid::moved`. A point also has `point`. A value loses its frame only
  through one of these calls
- `FrameMove::new` refuses transforms that mirror or stretch, because sizes would differ between the frames

## What to know

- `to_bed_frame` transforms the whole part to find its lowest point, so store the result
- `BedFrame` is computed before the plate layout, which moves a part and can rotate it by a quarter turn. Each part has its own, so do not
  compare the bed points of two parts
- The pieces of a split part have different positions on the bed, so `to_bed_frame` refuses such a part. The transform to the assembled object still works
- These types are for models in Rust. The [language](language.md) has plain points, and its `frame` joins [bars](frames.md)
