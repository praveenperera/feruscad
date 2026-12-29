# Broken and dense meshes

A mesh from a scanner or a modeling program is often not a valid solid: triangles are missing, inverted or duplicated, or there are walls
inside. `solids()` refuses such a mesh and gives the position. `repaired` makes a valid solid from it and reports what it changed.

```rust
use feruscad::{FaultCode, Fewer, FileUnit, MeshFile, Point3, Repair, Solid, mm, write_stl_text};

fn main() -> feruscad::Result<()> {
    // a ball whose file is missing a triangle
    let ball = Solid::sphere(mm(10.0), Point3::ORIGIN)?;
    let text = write_stl_text(&[ball.clone()], "ball")?;
    let lost = text.find("facet").unwrap()..text.find("endfacet").unwrap() + "endfacet".len();
    let text = [&text[..lost.start], &text[lost.end..]].concat();
    let file = MeshFile::stl(text.as_bytes(), FileUnit::Millimeter)?;
    let scan = &file.parts()[0];
    assert_eq!(scan.faults().open_edges, 3);
    assert_eq!(scan.solid().unwrap_err().code, FaultCode::OpenSurface);

    let fixed = scan.repaired(Repair::standard())?;
    println!("{}", fixed.report);
    assert_eq!(fixed.report.holes.len(), 1);
    assert!((fixed.solid.volume() - ball.volume()).abs() < ball.volume() * 1e-4);

    // no point of the surface moves by more than 0.05 mm
    let light = fixed.solid.with_fewer_triangles(Fewer::within(mm(0.05)))?;
    assert!(light.farthest <= mm(0.05));
    assert!(light.solid.triangle_count() < ball.triangle_count() / 2);
    Ok(())
}
```

## Repair

- `Repair::standard()` joins points up to 0.001 mm apart and closes holes up to 10 mm wide. It corrects triangle orientation, removes duplicate
  triangles, flaps and internal walls, and merges overlapping bodies
- `.close_holes(width)` allows wider holes, and `.allow_doubt(share)` a larger uncertainty in the volume. The fault gives a value that works
- `.cut_at(plane)` cuts a scan flat first, which is the best fix for a ragged bottom. It keeps the material in front of the plane
- `.drop_pieces(volume)` removes small loose pieces
- Read `report.holes` and `report.dropped` before you continue. A boss that stood on a missing face leaves no trace, so the repair cannot
  detect that it was there. `volume_doubt` is an estimate, not a bound: with the standard limits it was too small in 4 of 1,161 test
  parts, by 0.46 % of the volume at most
- `report.inner` lists the closed surfaces inside the material that were not kept as cavities. One that faces `Outward` is filled as
  a body, and one with inconsistent triangles is `Unclear`. Either can be an incorrectly written cavity, so its volume counts as
  doubt, and `repaired` refuses a large one and gives its position
- A mesh that `repaired` refuses can still work with `scan.voxel_repaired(Sampling::cell(size)?, ThinParts::Refuse)`, which rebuilds the part
  from voxels and rounds its edges. It closes holes of any width silently, see [fields.md](fields.md)

## Fewer triangles

- `with_fewer_triangles(Fewer::within(distance))` simplifies scans and solids from a grid. No point of the surface moves farther than the distance. This
  bound is proven, not only measured
- Edges that turn by 30 degrees or more are kept. `.keep_edges(angle)` changes that
- A thin wall or gap moves by at most a quarter of its thickness
- `grid_error()` of the new solid increases by the distance, so a check that needs more accuracy answers `not_clear`
- `simplified()` only removes redundant triangles from flat faces, and moves nothing
