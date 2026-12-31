//! Corner paints in the shared and placed 3MF readers

use std::io::{Cursor, Write};

use feruscad_files::{MeshAppearance, read_threemf, read_threemf_scene};
use feruscad_kernel::Color;
use zip::{ZipWriter, write::SimpleFileOptions};

const COLORS: &str = r##"<colorgroup id="2">
    <color color="#AABBCC"/><color color="#aabbccFF"/>
    <color color="#AABBCD"/><color color="#AABBCC80"/>
</colorgroup>"##;

fn triangle(
    resources: &str,
    object: &str,
    corners: &str,
    expected: Option<&str>,
) -> MeshAppearance {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("3D/3dmodel.model", SimpleFileOptions::default())
        .unwrap();
    write!(
        zip,
        r#"<model><resources>{resources}
            <object id="1" {object}><mesh>
                <vertices>
                    <vertex x="0" y="0" z="0"/>
                    <vertex x="1" y="0" z="0"/>
                    <vertex x="0" y="1" z="0"/>
                </vertices>
                <triangles><triangle v1="0" v2="1" v3="2" {corners}/></triangles>
            </mesh></object>
        </resources><build><item objectid="1"/></build></model>"#
    )
    .unwrap();
    let data = zip.finish().unwrap().into_inner();
    let color: Option<Color> = expected.map(|rgb| rgb.parse().unwrap());
    let scene = read_threemf_scene(&data).unwrap();
    assert_eq!(scene.instances.len(), 1);
    assert_eq!(scene.instances[0].mesh.colors(), &[color]);
    let file = read_threemf(&data).unwrap();
    assert_eq!(file.parts.len(), 1);
    assert_eq!(file.parts[0].mesh.colors(), &[color]);
    assert_eq!(file.parts[0].color, color);
    scene.instances[0].appearance
}

#[test]
fn different_entries_with_the_same_rgb_are_flat() {
    for (object, corners) in [
        ("", r#"pid="2" p1="0" p2="1" p3="1""#),
        (r#"pid="2" pindex="1""#, r#"p2="0""#),
        (r#"pid="2" pindex="1""#, r#"pid="2" p3="0""#),
    ] {
        let a = triangle(COLORS, object, corners, Some("#AABBCC"));
        assert!(!a.gradients && !a.transparent && !a.named_material && !a.non_plain);
    }
}

#[test]
fn either_other_corner_can_differ_from_the_first() {
    let object = r#"pid="2" pindex="2""#;
    for corners in [r#"p1="0" p2="2" p3="1""#, r#"p1="0" p2="1" p3="2""#] {
        let a = triangle(COLORS, object, corners, Some("#AABBCC"));
        assert!(a.gradients && !a.transparent && !a.named_material && !a.non_plain);
    }
    let a = triangle(COLORS, object, r#"pid="2" p3="0""#, Some("#AABBCD"));
    assert!(a.gradients && !a.non_plain);
    let a = triangle(COLORS, object, r#"pid="7" p3="0""#, Some("#AABBCD"));
    assert!(!a.gradients && a.non_plain);
}

#[test]
fn a_conflicting_list_keeps_only_the_object_color_for_display() {
    let bases = r##"<basematerials id="3">
        <base name="#112233" displaycolor="#112233"/>
        <base name="Clay" displaycolor="#44556680"/>
    </basematerials>"##;
    let resources = format!("{COLORS}{bases}");
    let object = r#"pid="2" pindex="1""#;
    for corners in [
        r#"pid="7""#,
        r#"pid="7" p3="0""#,
        r#"pid="7" p2="3""#,
        r#"pid="3""#,
        r#"pid="3" p2="0""#,
    ] {
        let a = triangle(&resources, object, corners, Some("#AABBCC"));
        assert!(a.non_plain && !a.gradients && !a.transparent && !a.named_material);
    }

    // Even the same index as the object refers to the other list here.
    let a = triangle(&resources, object, r#"pid="3" p3="1""#, Some("#AABBCC"));
    assert!(a.non_plain && !a.gradients && a.transparent && a.named_material);

    let a = triangle(&resources, object, r#"pid="3" p1="0""#, Some("#112233"));
    assert!(!a.non_plain && !a.gradients && !a.transparent && !a.named_material);
}

#[test]
fn opacity_and_material_labels_survive_as_separate_loss_flags() {
    let a = triangle(COLORS, r#"pid="2""#, r#"p3="3""#, Some("#AABBCC"));
    assert!(a.transparent && !a.gradients && !a.named_material && !a.non_plain);

    let bases = r##"<basematerials id="2">
        <base name="#AABBCC" displaycolor="#AABBCC"/>
        <base name="Clay" displaycolor="#AABBCC"/>
    </basematerials>"##;
    let a = triangle(bases, r#"pid="2""#, "", Some("#AABBCC"));
    assert!(!a.named_material);
    let a = triangle(bases, r#"pid="2""#, r#"p1="0" p2="1""#, Some("#AABBCC"));
    assert!(a.named_material && !a.gradients && !a.transparent && !a.non_plain);
}

#[test]
fn an_unresolved_corner_supplies_no_rgb_for_comparison_or_output() {
    let a = triangle(COLORS, r#"pid="2""#, r#"p2="999999999""#, Some("#AABBCC"));
    assert!(a.non_plain && !a.gradients && !a.transparent && !a.named_material);

    let a = triangle(COLORS, r#"pid="2""#, r#"p1="9" p3="3""#, None);
    assert!(a.non_plain && a.transparent && !a.gradients && !a.named_material);

    let a = triangle(COLORS, r#"pid="2""#, r#"p2="9" p3="2""#, Some("#AABBCC"));
    assert!(a.non_plain && a.gradients);
}

#[test]
fn texture_coordinates_are_not_colors() {
    let texture = r#"<texture2dgroup id="3" texid="4">
        <tex2coord u="0" v="0"/><tex2coord u="1" v="0"/><tex2coord u="0" v="1"/>
    </texture2dgroup>"#;
    let resources = format!("{COLORS}{texture}");
    let corners = r#"pid="3" p1="0" p2="1" p3="2""#;
    let a = triangle(&resources, r#"pid="2""#, corners, None);
    assert!(a.non_plain && !a.gradients && !a.transparent && !a.named_material);
}

#[test]
fn a_list_alone_does_not_select_its_first_entry() {
    let a = triangle(COLORS, "", r#"pid="2""#, None);
    assert!(a.non_plain && !a.gradients);
    let a = triangle(COLORS, "", r#"pid="2" p2="3""#, None);
    assert!(a.non_plain && !a.gradients && a.transparent);
    let a = triangle(COLORS, "", "", None);
    assert!(!a.non_plain && !a.gradients);
}
