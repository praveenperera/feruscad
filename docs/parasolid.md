# Parasolid XT and XB

**Output is unverified by a licensed Parasolid kernel.** FerusCAD writes
`APPL=FerusCAD` and this status in the header of each file. Native acceptance
in Parasolid and SOLIDWORKS has not been tested.

The clean-room Rust writer builds the records from the model. It uses no
donor file or vendor library. The reader and writer work on bytes in memory,
including on `wasm32-unknown-unknown`. The public API uses millimeters.

## Write and read a part

```rust
use feruscad_files::{
    ParasolidAssembly, ParasolidSchema, read_parasolid, write_parasolid_xb,
    write_parasolid_xt,
};
use feruscad_kernel::{BoxPosition, ORIGIN, block, v3};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let shape = block(v3(20., 12., 8.), BoxPosition::Corner(ORIGIN))?.painted();
    let part = ParasolidAssembly::part("Base", &shape)?;
    let schema = ParasolidSchema::V13006;
    let text = write_parasolid_xt(&part, schema)?;
    let binary = write_parasolid_xb(&part, schema)?;
    assert_eq!(text.report, binary.report);

    let model = read_parasolid(&binary.data)?;
    assert!(model.report.missing.is_empty());
    assert!(model.report.missing_occurrences.is_empty());
    assert!(model.report.missing_names.is_empty());
    assert!(model.report.missing_colors.is_empty());
    assert_eq!(model.bodies.len(), 1);
    assert!((model.bodies[0].solid.volume() - 1920.).abs() < 1e-8);
    Ok(())
}
```

Use `text.data.as_bytes()` for a text file (`.x_t`) and `&binary.data` for a
neutral binary file (`.x_b`). Both writers use the same record layout.
`V12006` accepts printable ASCII names. `V13006` also accepts Unicode through
U+FFFF. Names have 1 to 255 characters and must contain a visible character.

## Assemblies and design information

Put each child and its rigid placement in `ParasolidAssembly::Group`. Each
placement maps the child into its parent. Use the same `&Painted` for copies
that share a definition. The first name labels the definition. A different
name on a later copy labels that instance.

The writer keeps planes, cylinders, cones, spheres, tori, clamped B-splines
and face colors. It represents a hyperbola or parabola with one or more rational
quadratic splines. It splits a full patch at a crease when it can preserve the
boundary. It refuses a crease through an unsupported trim.

Use `report.intent.kept`, `changed` and `lost` with the categories in
`feruscad_files::parasolid::intent`. Counts include each shared definition
once. A part with several bodies becomes a group. This group counts
toward the limit of 64 placement levels. Empty groups and face
names are omitted. Files do not carry feature history, parameters,
constraints, mates, requirements or verification results.

## Check import coverage

`read_parasolid` detects text and neutral binary transmissions. It reads the
two output layouts, a subset of fixed 38101, and selected extensions of
13006. An unsupported embedded field count gives `ParasolidReadError::Unsupported`
with the record kind. The reader rejects nonrigid placements,
truncated streams and cycles in the assembly tree. It limits input to
32 MiB, 200,000 records, 100,000 expanded nodes and 64 placement levels.

A successful read can contain **only part of an assembly**. Check
`report.missing` for each omitted body, all its face numbers and the first
failure. An edge without a supported shared curve gives the face, edge
and curve numbers. Zero means the curve was absent. Check
`report.missing_occurrences` for the affected placements.

The reader accepts names up to 1,024 bytes in UTF-8. It prefers a usable
Unicode name (8038) and falls back to plain text (8017). An owner with
name attributes appears in `report.missing_names` only if no name is usable.
Empty, unreadable and overlong names do not prevent import of the geometry.

The reader accepts RGB attributes 8001 and 8040 on bodies and faces.
`body.color` is the base color. Each explicit color in `body.faces`
overrides it on that face. Use `body.painted()?` to get a `Painted` solid
with both applied. Check `report.missing_colors` for owners of attributes
that were empty, invalid or could not be applied to the imported geometry.

Each accepted body has a closed editable `Solid` in local coordinates.
All material regions of a solid stay together in one definition. General
and other non-solid bodies appear in `report.missing`.
The reader can sew coincident boundaries and correct loop directions.
It rejects edge gaps above 0.00001 mm. Curved solids use the kernel's
standard tessellation tolerance for measurements. Source face numbers and
colors are in `body.faces`. Match each occurrence to `body.id`, then use
`body.solid.moved(occurrence.placement.map())` for world coordinates.
The occurrence path lists the instance records in order. Use
`model.instances` for parent links and local placements. Look up labels
in `model.names` by record number.

## Independent checks

Offline checks use `golf_xt` to inspect topology and `parasolid-core` to
compare text and binary records where its layout is available. A separate
check converts files with `golf_xt_step` and uses Open Cascade through
OCP 7.9.3.1 to check closed shells, validity, analytical volumes, cuts
and fillets. These checks cannot establish native Parasolid or SOLIDWORKS
compatibility.
