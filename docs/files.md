# Files of other programs

A scan, a downloaded part, a panel from a drawing program or a logo comes in as a solid or a drawing, and goes on like one
that the model made. The model reads the bytes, and `feruscad` reads the format.

```rust
use feruscad::{DrawingFile, FileUnit, MeshFile, ScaleSource, Solid, mm, write_stl_text};

fn main() -> feruscad::Result<()> {
    // a panel from a drawing program, with its size in real units
    let svg = br#"<svg width="60mm" height="40mm" viewBox="0 0 60 40">
        <rect width="60" height="40" rx="5"/>
        <circle cx="30" cy="20" r="8"/>
        <text x="4" y="8">front</text>
    </svg>"#;
    let file = DrawingFile::svg(svg)?;
    assert_eq!(file.scale_source(), ScaleSource::File);
    // letters have to be paths, so the text is left out, and the file says so
    assert_eq!(file.skipped(), [("text".to_owned(), 1)]);
    let panel = file.drawing()?.extrude(mm(3.0))?;
    assert_eq!(panel.bounds().size().x, mm(60.0));

    // an STL file has no unit, so the model says which one it is
    let bytes = write_stl_text(&[panel], "panel")?;
    let scan = MeshFile::stl(bytes.as_bytes(), FileUnit::Millimeter)?.solid()?;
    let slot = Solid::block(mm(4.0), mm(30.0), mm(10.0), (mm(10.0), mm(-20.0), mm(0.0)))?;
    assert!(scan.cut(&slot)?.volume() < scan.volume());

    // a fault names the line
    let fault = DrawingFile::svg(b"<svg>\n<circle r='much'/></svg>").unwrap_err();
    assert_eq!(fault.to_string(), "SVG file: line 2: a number is missing or malformed [bad_file]. \
        Hint: check that this is a file of the named format, and export it again");
    Ok(())
}
```

| File | Call | Unit |
| --- | --- | --- |
| STL, binary or text | `MeshFile::stl(bytes, unit)` | none in the format, so name it |
| OBJ | `MeshFile::obj(bytes, unit)` | none in the format, so name it |
| 3MF | `MeshFile::threemf(bytes)` | from the file. The format says millimeters where it is left out |
| GLB | `MeshFile::glb(bytes)` | meters by the format. `glb_in(bytes, unit)` for programs that wrote others |
| DXF as text | `DrawingFile::dxf(bytes, &options)` | from the file, or from `options.unit` |
| SVG | `DrawingFile::svg(bytes)` | from a `width` in mm, cm, in, pt, pc or Q, or `svg_in(bytes, unit)` |
| The `d` of an SVG path | `DrawingFile::svg_path(d, unit)` | name it |
| PNG as heights | `HeightPicture::png(bytes, channel)` | heights from 0 to 1, in 65,536 steps with 16 bits |

- `scale_source()` is `Assumed` when a drawing names no unit. A unit is one millimeter then. Check a size that you know before
  you use the drawing
- `parts()` of a mesh file have a name, and in 3MF and GLB files a color. A 3MF part of a slicer also has its filament
  `slot()`. `solids()` splits a part into its bodies, and `painted()` gives them with the colors of their faces
- A mesh that is open, inside out or passes through itself is a fault with the place. Nothing is repaired in silence. `repaired()`
  makes a solid of it and says what it changed, as [repair.md](repair.md) shows
- `outlines()` of a drawing file have the layer or the `id` as their name. Take them one by one when some are open or cross each
  other. `open_paths()` gives the ones that are open, and `close()` joins the ends of one
- `DxfOptions { layer, .. }` reads one layer. All others are ignored then, with everything in them that the reader does not know
- By default DXF import joins matching endpoints across layers. Set `keep_layers: true` in `DxfOptions` to keep the paths on each layer separate. File conversion uses this setting
- `skipped()` counts what is left out: texts, blocks, hatches and hidden shapes of drawings, `clip-path` and `mask`, whose
  shapes stay whole, and supports, hidden meshes and lines of meshes. What would change a shape, such as a pose or packed triangles, is a fault instead
- A file may have up to 512 MB and 4,000,000 triangles, or 200,000 curves
- `write_obj` and `write_stl_text` write solids for other programs. For a printer, export the verified design
- `write_glb` writes them for a page or a phone, as [below](#a-glb-file-for-a-page-or-a-phone)
- `Blueprint` writes flat drawings as DXF and SVG files, as [sketches.md](sketches.md#files-for-a-laser-cutter) shows
- [step.md](step.md) shows how to read a STEP file of a maker, and how to write one for a CAD program
- [iges.md](iges.md) shows how to write closed IGES solids with the Rust library `feruscad_files`
- [parasolid.md](parasolid.md) shows how to read and write Parasolid XT and XB solids and check for missing bodies
- [freecad.md](freecad.md) shows how to write a FreeCAD document with sketches and features that a person can change

`Painted` holds a solid with colors and tags on its faces, which `join`, `cut` and `moved` carry along.
`solid.painted().with_face_color(&face, color)?` starts one.

## Neutral 3MF models

Use `feruscad convert assembly.step --to 3mf` for the nominal assembly.
The Core model contains shared mesh definitions, names, display colors and
placements in millimeters. It has no printer profile, bed layout, filament
settings or print compensation. Use the verified design export for a slicer project.

In Rust, `feruscad_files::write_threemf` takes a slice of `ThreeMfObject` values.
Give each solid its name, painted shape and list of transforms. The writer
stores the mesh once. Use `threemf_name` to prepare a label before writing.
A partly painted mesh uses light gray (`#C8C8C8`) for its unpainted faces.
A mesh without paint has no material. `read_threemf_scene` gives the local
meshes, transforms and any loss of textures or gradients. `read_threemf`
gives the triangles at their final positions.

The [conversion commands](command.md) also read 3MF, GLB, STL and OBJ and
write any of these four formats. Always supply the input unit for STL and OBJ.
The output coordinates of these two formats use millimeters.

## A GLB file for a page or a phone

GLB is the binary form of glTF 2.0, which browsers, phones and renderers show. `feruscad export part.fcad --glb part.glb` writes the finished
object of a design, and `verified.glb()?` does so in Rust. Loose solids go in one by one, or as the parts of a `StepAssembly`:

```rust
use feruscad::{Color, MeshFile, Move, Solid, StepAssembly, mm, write_glb};

fn main() -> feruscad::Result<()> {
    let plate = Solid::block(mm(40.0), mm(20.0), mm(4.0), (mm(0.0), mm(0.0), mm(2.0)))?;
    let bolt = Solid::cylinder(mm(3.0), mm(12.0), (mm(0.0), mm(0.0), mm(4.0)))?;
    let alone = write_glb("plate", &plate)?;
    assert_eq!((alone.part_count(), alone.triangle_count()), (1, 12));

    let steel = Color::rgb(160, 165, 170);
    let places = [-12.0, 12.0].map(|x| Move::shift((mm(x), mm(0.0), mm(0.0))));
    let mount = StepAssembly::new("mount")?
        .with("plate", &plate)?
        .with_copies("bolt", bolt.painted().with_color(steel), places)?
        .write_glb()?;
    // both bolts share their triangles
    assert_eq!((mount.part_count(), mount.mesh_count()), (3, 2));

    // it comes back in millimeters and with z up
    let back = MeshFile::glb(mount.bytes())?;
    let names: Vec<&str> = back.parts().iter().map(|p| p.name()).collect();
    assert_eq!(names, ["plate", "bolt", "bolt"]);
    assert!((back.parts()[2].bounds()?.high().z.in_mm() - 16.0).abs() < 1e-4);
    // std::fs::write("mount.glb", mount.bytes()) saves it
    Ok(())
}
```

- **Lengths are in meters and y is up**, as the format wants it. The front of a model, which looks along -y, faces the viewer
- **Groups and parts are nodes** with their names and places: a part of several bodies is a group of them, and so is each rigid group of a
  verified design. Copies share one mesh
- **Round faces look round and edges stay sharp.** Each corner has the direction of its surface, so light on a hole goes around it without
  facets, and its rim is a clean line
- **Colors are plain materials without metal.** A part with several colors has one group of triangles for each. What has no color is light
  gray, `#C8C8C8`
- The writer rounds coordinates to 32 bits in meters. It refuses flat triangles, open surfaces and parts that lose their volume or turn
  inside out. After placement, every rounded corner must be within 1 km of the origin along each axis. The limit is 4,000,000 triangles
  across all copies
