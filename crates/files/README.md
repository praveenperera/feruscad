# feruscad-files

File readers, writers and parametric history for FerusCAD. Lengths use millimeters.

For a verified FreeCAD assembly, use `Rebuilt::write_editable_freecad_assembly`
with the verified bodies, their model keys and a `HistoryMode`. Inspect
`FcstdFile::assembly` for native joints, driven placements, saved transforms
and unsupported relationships. Strict mode refuses a missing relationship.
Allow-fixed mode reports the loss and retains any surviving joints.

[Apache-2.0](LICENSE) · [Third-party notices](NOTICES.md)
