# Grids: blends, lattices, hollows and repair

Some shapes have no exact construction: a rounded seam between any two solids, a lattice, a shell of a part with many curves, a scan with
holes. These calls sample the part on a voxel grid and build a new surface from it.

```rust
use feruscad::{
    Blend, Direction, Graded, Implicit, LatticeSurface, Point3, Ramp, Sampling, Solid, mm,
};

fn main() -> feruscad::Result<()> {
    let plate = Solid::block(mm(30.0), mm(20.0), mm(4.0), Point3::ORIGIN)?;
    let post = Solid::cylinder(mm(5.0), mm(10.0), Point3::ORIGIN)?;

    // a rounded seam, as left by a ball with a radius of 2 mm. Everything else stays exact
    let foot = plate.blend(&post, &Blend::of(mm(2.0)))?;
    assert!(foot.volume() > plate.join(&post)?.volume());

    // a block with a solid 1.2 mm wall and gyroid infill that gets thicker toward the bottom
    let block = Solid::block(mm(20.0), mm(20.0), mm(20.0), Point3::ORIGIN)?;
    let wall = Ramp { from: mm(-10.0), to: mm(10.0), first: mm(1.4), last: mm(0.8) };
    let wall = Graded::along(Direction::Z, wall);
    let gyroid = Implicit::lattice(LatticeSurface::Gyroid, mm(8.0), wall)?;
    let light = block.infilled(&gyroid, mm(1.2), Sampling::cell(mm(0.4))?)?;
    assert!(light.volume() < block.volume() * 0.7);

    // the part reports the maximum error of the grid
    assert!(light.grid_error() < mm(0.7) && block.grid_error() == mm(0.0));

    // a wall needs at least two cells, and the fault has the minimum thickness
    let fault = block.latticed(&gyroid, Sampling::cell(mm(0.5))?).unwrap_err();
    assert_eq!(fault.code.as_str(), "too_thin");
    assert_eq!(fault.required, Some(mm(1.0).into()));
    Ok(())
}
```

## Steps

- `a.blend(&b, &Blend::of(radius))` joins two solids and fills the seam. `.beside(&top)` leaves a flat face unchanged, and `.on_cells(size)`
  overrides the default cell size, a tenth of the radius
- `infilled` puts a lattice inside a closed wall, and `latticed` keeps the lattice alone
- `voxel_offset` grows or shrinks, and `voxel_shell` hollows. The cavity is sealed, so cut an opening or a drain
- `voxel_join`, `voxel_cut` and `voxel_common` are for parts that the exact calls refuse. Try `join`, `cut` and `common` first
- `Solid::voxel_repair` takes loose triangles with holes, duplicates or intersections, and `voxel_repaired` a part from a file. Try the exact
  [repair](repair.md) first. The voxel repair closes every hole with a
  guess, and unlike `repaired` it does not report how uncertain that makes the volume
- `Implicit` holds shapes defined by distance functions: `sphere`, `block`, `capsule`, `sweep` and others. They join with `smooth_join`, repeat with
  `lattice` and `struts`, and become a solid with `to_solid`

## Cells

- A wall, bar or gap needs two cells. A thinner one is refused with its position and never dropped silently
- A sharp edge is rounded by up to 0.9 of a cell, so cut screw holes and flat faces after the grid step, not before
- If you want to select a round face afterwards, its radius should be at least four cells. With fewer it breaks into flat facets
- Halving the cell size takes 8 times the memory. A grid with too many samples is refused before sampling, and the fault gives a cell size that fits
- A check whose tolerance is within the grid error answers `not_clear`, never `holds`. Use smaller cells, or leave more clearance
