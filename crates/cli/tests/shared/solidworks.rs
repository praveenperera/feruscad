//! Synthetic SOLIDWORKS documents for command tests

use cfb::{CompoundFile, Version};
use feruscad_exchange::write_solidworks_fixed;
use feruscad_kernel::{BoxPosition, ORIGIN, Placement, block, v3};
use std::io::{Cursor, Write};

pub const STILL: &str = "1 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1";

pub fn plate() -> Vec<u8> {
    let solid = block(v3(20., 16., 10.), BoxPosition::Corner(ORIGIN)).unwrap();
    write_solidworks_fixed("Plate", &solid, Placement::STILL)
        .unwrap()
        .bytes
}

pub fn assembly(links: &[(&str, &str)]) -> Vec<u8> {
    let entries: Vec<_> = links.iter().map(|&(name, tr)| (name, tr, "")).collect();
    assembly_with_attrs(&entries)
}

pub fn assembly_with_attrs(links: &[(&str, &str, &str)]) -> Vec<u8> {
    let mut files = String::new();
    let mut models = String::new();
    let mut instances = String::new();
    for (index, (name, transform, extra)) in links.iter().enumerate() {
        let id = index + 1;
        let kind = if name.to_ascii_lowercase().ends_with(".sldasm") {
            "ASSEMBLY"
        } else {
            "PART"
        };
        files += &format!(r#"<swFile id="f{id}" swDocType="{kind}" swPath="{name}"/>"#);
        models +=
            &format!(r#"<swModel id="m{id}" swFileRef="f{id}" swConfigurationName="Default"/>"#);
        instances += &format!(
            r#"<swReference id="{id}" swModelRef="m{id}" swTransform="{transform}"{extra}/>"#
        );
    }
    let tree = format!(
        r#"<swSolidWorks><swHeader><swFile id="root" swDocType="ASSEMBLY" swPath="root.sldasm"/>{files}</swHeader>
        <swModelList><swModel id="base" swFileRef="root">{instances}</swModel>{models}</swModelList>
        <swConfigurationList><swConfiguration swName="Default" swModelRef="base" swMostRecentConfiguration="YES"/></swConfigurationList></swSolidWorks>"#
    );
    let mut file = CompoundFile::create_with_version(Version::V3, Cursor::new(vec![])).unwrap();
    file.create_storage("swXmlContents").unwrap();
    file.create_stream("swXmlContents/COMPINSTANCETREE")
        .unwrap()
        .write_all(tree.as_bytes())
        .unwrap();
    file.flush().unwrap();
    file.into_inner().into_inner()
}
