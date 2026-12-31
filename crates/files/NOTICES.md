# Notices

## FreeCAD assembly joints

FerusCAD adapts joint records and properties from `cadmpeg-codec-freecad`
(`src/joint.rs` and `src/native/joint.rs`) by the cadmpeg contributors,
[cadmpeg/cadmpeg at 71c68fb86c24df517affbbd4332b94ee3fc9c56c](https://github.com/cadmpeg/cadmpeg/tree/71c68fb86c24df517affbbd4332b94ee3fc9c56c),
under the [Apache License 2.0](LICENSE). The workspace uses cadmpeg 0.7.17.

FerusCAD changed the records to write native joints and ground objects,
read XML properties as a stream and reject incomplete references. The
FreeCAD writer derives connector frames and placement expressions from
the rebuilt FerusCAD model.
