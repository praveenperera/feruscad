# feruscad

The typed SDK of [FerusCAD](https://github.com/praveenperera/feruscad) for parts that a 3D printer makes. Every step that can go wrong returns
a fault, and none returns a damaged shape.

```rust
use feruscad::{Point3, Solid, mm};

fn main() -> feruscad::Result<()> {
    let post = Solid::cylinder(mm(4.0), mm(10.0), Point3::ORIGIN)?;
    let long = post.moved(Point3::new(mm(0.0), mm(0.0), mm(5.0)))?;
    assert_eq!(long.bounds().high().z, mm(15.0));
    Ok(())
}
```

`Design::document()` and `Verified::document()` show the inputs, requirements,
body construction and evaluated surfaces before print preparation.
Use `Solid::construction().parents()` to inspect every input of a step.
`Verified::identity()` identifies the definition, geometry and check assumptions.
`Verified::bind_artifact(bytes)` adds the exact file identity. Only a new
verification can approve an edited design.

`slicer::OrcaSlicer` estimates print time and material for a verified design with
three flattened presets. The machine's rectangular `printable_area` must start at
(0, 0) and match the printer bed. Its four corners can be an array or a
comma-separated string. The filament needs a positive, finite
`filament_density`. Keep `gcode_label_objects` on in the process preset.
Each plate needs positive mass and G-code that shows
extrusion for every packed part. An enclosing `Budget::stop_with` can interrupt a slice.
The estimate records whether the slicer supplied structured warnings. Profile
substitutions show the original and replacement values, even on refusal.
Serialized profile paths use display text. The SHA-256 digest identifies the original file contents.
Both `slicer::Error::Refused` and `slicer::Error::Exit` include the end of each output stream.
On Unix the runner stops the slicer's process group before it reaps the child.
If the runner cannot remove the run directory after 1.5 seconds of retries,
`slicer::Error::Cleanup` gives its path and the operating system error.

The command `feruscad` is in the crate [feruscad-cli](https://crates.io/crates/feruscad-cli). It needs no compiler for its models. The
[pages about the SDK](https://github.com/praveenperera/feruscad/tree/master/docs) have more examples.

[Fit coupons and print records](https://github.com/praveenperera/feruscad/blob/master/docs/feedback.md) show how to check a fit and use caliper readings to estimate the next print.

It is early, and names still change.
