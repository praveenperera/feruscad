//! Turn shared file meshes into selectable, closed bodies without repair

use std::collections::{HashMap, HashSet};

use feruscad_files::{
    ColoredMesh, FileUnit, ImportError, ImportErrorKind, MeshAppearance, MeshAxes, MeshInstance,
    mesh_of, read_glb_instances, read_obj_details, read_stl_details, read_threemf_scene_within,
};
use feruscad_kernel::{Affine, Mesh, Painted, ShapeError, ShapeErrorKind, limit_now};

use crate::select::Colors;
use crate::{ExchangeError, Format, Inventory, Item, Model, Outcome, Refusal, Transfer};

#[derive(Debug)]
pub(super) struct Definition {
    pub solids: Vec<Painted>,
    pub places: Vec<Occurrence<String>>,
    pub colors: Colors,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Occurrence<N> {
    pub name: N,
    pub at: Affine,
    pub axes: MeshAxes,
}

pub(super) fn detect(name: &str, bytes: &[u8], text: &[u8]) -> Option<Format> {
    // arbitrary binary STL titles may look like another format
    if let Some(count) = bytes.get(80..84)
        && u64::from(u32::from_le_bytes(count.try_into().unwrap())) * 50 + 84 == bytes.len() as u64
    {
        return Some(Format::Stl);
    }
    if bytes.starts_with(b"PK\x03\x04") {
        return Some(Format::Threemf);
    }
    if bytes.starts_with(b"glTF") {
        return Some(Format::Glb);
    }
    let word = text.split(u8::is_ascii_whitespace).next()?;
    if word.eq_ignore_ascii_case(b"solid") {
        return Some(Format::Stl);
    }
    let first = text
        .split(|&c| c == b'\n')
        .map(<[u8]>::trim_ascii_start)
        .find(|line| !line.is_empty() && !line.starts_with(b"#"));
    if let Some(line) = first
        && matches!(
            line.split(u8::is_ascii_whitespace).next()?,
            b"v" | b"o" | b"g" | b"mtllib" | b"usemtl" | b"vn" | b"vt" | b"s"
        )
    {
        return Some(Format::Obj);
    }
    if text.starts_with(b"<")
        || text.starts_with(b"0")
        || text.starts_with(b"999")
        || text.starts_with(b"ISO-")
        || text.starts_with(b"/*")
    {
        return None;
    }
    match name.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "stl" => Some(Format::Stl),
        "obj" => Some(Format::Obj),
        _ => None,
    }
}

fn plain(definition: usize, name: String, mesh: Mesh) -> MeshInstance {
    MeshInstance {
        definition,
        name,
        mesh: mesh.into(),
        place: Affine::IDENTITY,
        axes: MeshAxes::Rigid,
        collapsed: 0,
        appearance: MeshAppearance::default(),
    }
}

pub(super) fn open(
    name: &str,
    bytes: &[u8],
    format: Format,
    unit: Option<FileUnit>,
    expanded_bytes: usize,
) -> Result<(Inventory, Model), ExchangeError> {
    let mut inv = Inventory::new(name, format, None);
    if matches!(format, Format::Glb | Format::Threemf) && unit.is_some() {
        return Err(Refusal::InvalidInput {
            message: "3MF and GLB units come from the file".into(),
        }
        .into());
    }
    let required = || {
        unit.ok_or(Refusal::UnspecifiedUnits {
            remedy: "Specify --unit um|mm|cm|m|in|ft",
        })
    };
    let (instances, skipped, scale) = match format {
        Format::Threemf => {
            let file = read_threemf_scene_within(bytes, expanded_bytes).map_err(|error| {
                if matches!(error.kind, ImportErrorKind::TooLong { .. }) {
                    Refusal::LimitExceeded.into()
                } else {
                    ExchangeError::from(error)
                }
            })?;
            if file.metadata {
                inv.transfers.push(
                    Transfer::imported(
                        "document",
                        "metadata",
                        Outcome::Unsupported,
                        "3mf_metadata_omitted",
                    )
                    .detail("Slicer settings and other package metadata are omitted"),
                );
            }
            (file.instances, file.skipped, file.millimeters_per_unit)
        }
        Format::Glb => {
            let (instances, skipped) = read_glb_instances(bytes)?;
            inv.transfers.push(Transfer::imported(
                "document",
                "axes",
                Outcome::Translated,
                "y_up_to_z_up",
            ));
            (instances, skipped, FileUnit::Meter.millimeters())
        }
        Format::Stl => {
            let unit = required()?;
            let file = read_stl_details(bytes, unit)?;
            let count = file.facets.len();
            let mesh = mesh_of(file.facets)?;
            let mut names = file.names.into_iter();
            let first = names.next().unwrap_or_default();
            let name = if names.all(|name| name == first) {
                first
            } else {
                inv.transfers.push(
                    Transfer::imported(
                        "mesh-1",
                        "name",
                        Outcome::Unsupported,
                        "multiple_stl_names",
                    )
                    .detail("The text STL has different solid names in one mesh"),
                );
                String::new()
            };
            let mut instance = plain(0, name, mesh);
            instance.collapsed = count - instance.mesh.mesh().triangles().len();
            (vec![instance], 0, unit.millimeters())
        }
        Format::Obj => {
            let unit = required()?;
            let file = read_obj_details(bytes, unit)?;
            if file.vertex_colors {
                inv.transfers.push(
                    Transfer::imported(
                        "document",
                        "color",
                        Outcome::Unsupported,
                        "obj_vertex_colors_omitted",
                    )
                    .detail("OBJ vertex colors do not transfer"),
                );
            }
            if file.groups {
                inv.transfers.push(
                    Transfer::imported(
                        "document",
                        "group_name",
                        Outcome::Unsupported,
                        "obj_groups_omitted",
                    )
                    .detail("OBJ group names do not transfer. Object records define the parts"),
                );
            }
            if file.materials {
                inv.transfers.push(Transfer::imported(
                    "document",
                    "materials",
                    Outcome::Unsupported,
                    "obj_material_library_omitted",
                ));
            }
            collapsed(&mut inv, "document", file.collapsed);
            let instances = file
                .parts
                .into_iter()
                .enumerate()
                .map(|(i, p)| plain(i, p.name, p.mesh))
                .collect();
            (instances, file.skipped, unit.millimeters())
        }
        _ => return Err(Refusal::UnsupportedFormat.into()),
    };
    inv.millimeters_per_unit = Some(scale);
    let reason = if unit.is_some() {
        "caller_scale_to_mm"
    } else {
        "physical_scale_to_mm"
    };
    inv.transfers.push(
        Transfer::imported("document", "units", Outcome::Translated, reason)
            .detail(format!("{scale} mm per source unit")),
    );
    if skipped > 0 {
        let reason = match format {
            Format::Threemf => "non_model_or_empty",
            Format::Glb => "hidden_or_non_triangle_mesh",
            _ => "empty_mesh",
        };
        inv.occurrences.incomplete = skipped;
        inv.transfers.push(
            Transfer::imported("document", "occurrences", Outcome::Missing, reason).detail(
                format!("{skipped} skipped occurrences. Select available meshes explicitly"),
            ),
        );
    }
    let mut groups: Vec<(MeshInstance, Vec<Occurrence<String>>)> = Vec::new();
    let mut ids = HashMap::new();
    for mut instance in instances {
        let index = *ids.entry(instance.definition).or_insert(groups.len());
        let place = Occurrence {
            name: std::mem::take(&mut instance.name),
            at: instance.place,
            axes: instance.axes,
        };
        if index == groups.len() {
            groups.push((instance, Vec::new()));
        }
        groups[index].1.push(place);
    }
    let mut meshes = Vec::with_capacity(groups.len());
    for (instance, places) in groups {
        if let Some(limit) = limit_now() {
            return Err(limit.into());
        }
        let id = format!("mesh-{}", meshes.len() + 1);
        let count = places.len();
        collapsed(&mut inv, &id, instance.collapsed);
        let MeshAppearance {
            non_plain,
            gradients,
            transparent,
            named_material,
        } = instance.appearance;
        if named_material {
            inv.transfers.push(
                Transfer::imported(
                    &id,
                    "material_name",
                    Outcome::Unsupported,
                    "material_names_omitted",
                )
                .detail("Display colors do not retain material names"),
            );
        }
        if transparent {
            inv.transfers.push(
                Transfer::imported(&id, "opacity", Outcome::Unsupported, "transparency_omitted")
                    .detail("Transparent surfaces become opaque"),
            );
            inv.transfers.push(Transfer::imported(
                &id,
                "color",
                Outcome::Approximated,
                "opaque_rgb",
            ));
        }
        if non_plain {
            inv.transfers.push(
                Transfer::imported(&id, "appearance", Outcome::Unsupported, "no_plain_material")
                    .detail("Textures, vertex colors and non-plain materials do not transfer"),
            );
        }
        if gradients {
            inv.transfers.push(
                Transfer::imported(
                    &id,
                    "color",
                    Outcome::Approximated,
                    "vertex_gradient_flattened",
                )
                .detail("Each gradient triangle uses its first corner color"),
            );
        }
        let geometry = solids(&instance.mesh, &id, &mut inv.transfers);
        let missing = match &geometry {
            Ok(solids) => {
                inv.definitions.known += 1;
                inv.occurrences.known += count;
                if solids.len() > 1 {
                    inv.transfers.push(
                        Transfer::imported(
                            &id,
                            "assembly",
                            Outcome::Translated,
                            "separate_closed_bodies",
                        )
                        .detail(format!("{} closed solids in this mesh", solids.len())),
                    );
                }
                None
            }
            Err(error) => {
                inv.definitions.incomplete += 1;
                inv.occurrences.incomplete += count;
                inv.transfers.push(
                    Transfer::imported(&id, "topology", Outcome::Missing, "closed_mesh_required")
                        .detail(error.to_string()),
                );
                Some(error.to_string())
            }
        };
        let occurrences = (1..=count).map(|n| format!("{id}.{n}")).collect();
        inv.items.push(Item {
            id,
            name: places[0].name.clone(),
            occurrences,
            missing,
        });
        meshes.push(geometry.ok().map(|solids| Definition {
            solids,
            places,
            colors: if gradients || transparent {
                Colors::Approximated
            } else if format == Format::Threemf && non_plain {
                // A resolved first corner can still leave other 3MF paints unknown.
                Colors::Incomplete
            } else {
                Colors::Exact
            },
        }));
    }
    Ok((inv, Model::Meshes(meshes)))
}

fn collapsed(inv: &mut Inventory, id: &str, count: usize) {
    if count > 0 {
        inv.transfers.push(
            Transfer::imported(
                id,
                "topology",
                Outcome::Unsupported,
                "collapsed_triangles_omitted",
            )
            .detail(format!("{count} faces with coincident corners")),
        );
    }
}

fn solids(
    mesh: &ColoredMesh,
    id: &str,
    transfers: &mut Vec<Transfer>,
) -> Result<Vec<Painted>, ImportError> {
    let faults = mesh.mesh().faults();
    if !faults.is_clean() {
        transfers.push(
            Transfer::imported(id, "topology", Outcome::Unsupported, "mesh_edge_faults").detail(
                format!(
                    "{} open, {} crowded and {} reversed edges",
                    faults.open_edges, faults.crowded_edges, faults.turned_edges
                ),
            ),
        );
    }
    if faults.crowded_edges > 0 {
        return touching_bodies(mesh);
    }
    mesh.to_painted()
}

// give each closed run its own vertex indices so touching shells stay separate.
// the kernel assigns inward shells to their smallest enclosing outer shell
fn touching_bodies(source: &ColoredMesh) -> Result<Vec<Painted>, ImportError> {
    let mesh = source.mesh();
    let mut edges = HashSet::new();
    let mut indices = HashMap::new();
    let mut points = Vec::with_capacity(mesh.points().len());
    let mut triangles = Vec::with_capacity(mesh.triangles().len());
    for &[a, b, c] in mesh.triangles() {
        triangles.push([a, b, c].map(|id| {
            *indices.entry(id).or_insert_with(|| {
                points.push(mesh.points()[id]);
                (points.len() - 1) as u32
            })
        }));
        for (p, q) in [(a, b), (b, c), (c, a)] {
            if !edges.remove(&(q, p)) && !edges.insert((p, q)) {
                return Err(ShapeError::from(ShapeErrorKind::Open).into());
            }
        }
        if edges.is_empty() {
            indices.clear();
        }
    }
    if !edges.is_empty() {
        return Err(ShapeError::from(ShapeErrorKind::Open).into());
    }
    // reindexing leaves the triangle order intact, including colors on cavity faces
    Ok(Mesh::new(points, triangles)?.to_painted(source.colors())?)
}
