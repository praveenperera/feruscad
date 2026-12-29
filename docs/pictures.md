# Pictures of parts

A missing wall or a hole that ends too early does not show up in the numbers, so every export also renders the design. The heading of each
picture gives the dimensions and lists any problems, and red marks show their positions.

| File | Contents |
| --- | --- |
| `pictures/overview.png` | an overview of all printed parts, up to twelve |
| `pictures/assembled.png` | the assembled object from six sides, one of them a section view |
| `pictures/plate-1.png` | one plate on the printer bed, with one picture per plate |
| `pictures/parts/NAME.png` | one part in its print orientation, with overhangs in orange |
| `viewer.html` | interactive offline 3D viewer for desktop and mobile browsers. It [plays motions and the assembly](motion.md#playback-in-the-viewer) |

Parts use the colors of their filaments, and [reference parts](reference-parts.md) have their own colors. They appear in `assembled.png` and in
`viewer.html`, where a button hides them. A problem shown in a picture does not stop an export, because only the checks decide that. A picture
or `viewer.html` that cannot be written does not stop it either. `Export::notes` reports both as text. A picture that was modified by hand is kept. `pictures`
returns the PNGs without writing a folder, and `viewer` builds `viewer.html`:

```rust
use feruscad::{Design, Exceptions, Part, Point3, Printer, Solid, mm};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let post = Solid::cylinder(mm(20.0), mm(12.0), Point3::ORIGIN)?;
    let cap = Solid::cylinder(mm(24.0), mm(4.0), (mm(60.0), mm(0.0), mm(0.0)))?;
    let parts = vec![Part::new("post", &post)?, Part::new("cap", &cap)?];
    let design = Design::new(&Printer::unmeasured(), parts, vec![], vec![])?;

    let verified = design.verify(&Exceptions::none())?;
    let pictures = verified.pictures()?;
    let names: Vec<&str> = pictures.files.iter().map(|f| f.path()).collect();
    assert_eq!(names[0], "pictures/assembled.png");
    assert_eq!(names[4], "pictures/overview.png");
    assert!(pictures.notes.is_empty());

    let viewer = verified.viewer()?;
    assert_eq!(viewer.path(), "viewer.html");
    assert!(viewer.bytes().starts_with(b"<!DOCTYPE html>"));
    Ok(())
}
```

## Links into the viewer

The URL fragment (the part after `#`) of `viewer.html` sets the view, so a link can point to a specific place. It needs no server:

```text
viewer.html#view=front&cut=z:12&explode=0.4&hide=lid
```

| Key | Value |
| --- | --- |
| `view` | `front`, `back`, `left`, `right`, `top`, `bottom` or `iso` |
| `cut` | an axis and a position on it in mm, such as `x:0` or `z:12.5`. The half nearer to the viewer is removed |
| `explode` | a fraction from 0 to 1, or a percentage such as `40%` |
| `hide` | part names separated by commas. A `,`, `&` or `%` inside a name must be URL-encoded, such as `%2C` |

All keys are optional, and an omitted key keeps the viewer's default. Unknown keys and values are ignored, and the
rest still apply. The page also reacts to changes of the URL while it is open, and the sliders update the URL. See [motion](motion.md#a-link-to-a-view) for playback and percentage cuts.

## A picture before any check

`feruscad look` renders a model without a browser and without running checks. [command.md](command.md#a-picture-without-a-browser) lists its options.
`Design::look` is the Rust equivalent:

```rust
use feruscad::{Design, Direction, Look, LookFrom, Part, Plane, Point3, Printer, Solid, mm};

fn main() -> feruscad::Result<()> {
    let post = Solid::cylinder(mm(20.0), mm(12.0), Point3::ORIGIN)?;
    let cap = Solid::cylinder(mm(24.0), mm(4.0), (mm(0.0), mm(0.0), mm(12.5)))?;
    let parts = vec![Part::new("post", &post)?, Part::new("cap", &cap)?];
    let design = Design::new(&Printer::unmeasured(), parts, vec![], vec![])?;

    let cut = Plane::facing((mm(0.0), mm(0.0), mm(5.0)), Direction::Z)?;
    let looked = design.look(&Look {
        from: LookFrom::Top,
        cut: Some(cut),
        explode: 0.0,
        hide: vec!["cap".into()],
    })?;
    assert!(looked.png.starts_with(b"\x89PNG"));
    assert_eq!(looked.parts[0].name.as_str(), "post");
    assert_eq!(looked.hidden[0].as_str(), "cap");
    Ok(())
}
```

## Pictures of files

`feruscad-view` renders finished files as one PNG with several views and a section through the middle, or writes a self-contained offline 3D
HTML viewer when `-o` ends in `.html`. It needs no graphics card, window or network.

```sh
feruscad-view base.stl lid.stl -o parts.png                    # six views of two files
feruscad-view out/box -o plate.png --plate 1                   # an export folder with parts.json, laid out on the plate
feruscad-view out/box -o viewer.html                           # interactive offline 3D viewer from an export folder
feruscad-view base.stl -o cut.png --cut x=12 --sides cut,open  # show where a wall is thin
feruscad-view base.stl -o hole.png --features --zoom 20,8,5,6  # zoom to 6 mm around a point, with the holes numbered
```

It detects overlapping parts, a surface that is not closed, and a part that floats above its plate, and prints the text of the
heading. A broken file produces a picture only with `--flawed`, which shows its open edges.

The library `feruscad_view` renders the same sheets from Rust:

```rust
use feruscad_kernel::{BoxPosition, RoundOptions, block, cylinder, v3};
use feruscad_view::{Cut, Mesh, Part, Sheet, View};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let plate = block(v3(40.0, 30.0, 6.0), BoxPosition::Corner(v3(0.0, 0.0, 0.0)))?;
    let round = |z| RoundOptions { at: v3(20.0, 15.0, z), ..RoundOptions::default() };
    let hole = cylinder(4.0, 10.0, round(-2.0))?;
    let pin = cylinder(4.1, 12.0, round(0.0))?;
    let parts = vec![
        Part::new("plate", Mesh::of_solid(&plate.cut(&hole)?)?)?,
        Part::new("pin", Mesh::of_solid(&pin)?)?,
    ];

    let views = vec![View::Corner, View::Cut(Cut::y(15.0))];
    let drawing = Sheet::new("a pin in its hole", parts).with_views(views).with_width(1200).draw()?;

    // the pin is 0.1 mm too thick on every side
    assert_eq!(drawing.overlaps[0].names(), ["plate", "pin"]);
    assert!(drawing.problems[0].starts_with("collision 1: plate and pin share about"));
    // the pixel position of a point of the part
    let [x, _] = drawing.panes[1].pixel_of(v3(20.0, 15.0, 3.0));
    assert!((0.0..1200.0).contains(&x));
    let file: Vec<u8> = drawing.picture.to_png();
    assert!(!file.is_empty());
    Ok(())
}
```

- The same parts produce identical bytes on every machine and with any number of threads
- `Part::new` refuses a surface that is open or inside out, and gives the position. `Part::flawed` draws it with the fault in red
- Overlaps are detected with rays. An overlap less than 0.05 mm deep along a ray counts as touching. The volume in the heading is
  an estimate, and a rough one for an overlap that is much thinner than it is wide
- A picture is 900 to 3000 pixels wide and has at most 12 views, 20 million triangles and 100 million pixels. An interactive 3D viewer accepts
  at most 1 million triangles. Anything larger is refused before drawing starts
