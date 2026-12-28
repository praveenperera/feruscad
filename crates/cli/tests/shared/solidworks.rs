//! Synthetic SOLIDWORKS documents for command tests

use cfb::{CompoundFile, Version};
use feruscad_exchange::write_solidworks_fixed;
use feruscad_kernel::{BoxPosition, ORIGIN, Placement, block, v3};
use flate2::{Compression, write::ZlibEncoder};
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
    compound("COMPINSTANCETREE", tree(links).as_bytes())
}

pub fn compressed_assembly(size: usize) -> Vec<u8> {
    let mut xml = tree(&[]).into_bytes();
    xml.extend(b"<!--");
    xml.resize(size - 3, b'x');
    xml.extend(b"-->");
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&xml).unwrap();
    compound("COMPINSTANCETREE__ZLB", &encoder.finish().unwrap())
}

fn tree(links: &[(&str, &str, &str)]) -> String {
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
    format!(
        r#"<swSolidWorks><swHeader><swFile id="root" swDocType="ASSEMBLY" swPath="root.sldasm"/>{files}</swHeader>
        <swModelList><swModel id="base" swFileRef="root">{instances}</swModel>{models}</swModelList>
        <swConfigurationList><swConfiguration swName="Default" swModelRef="base" swMostRecentConfiguration="YES"/></swConfigurationList></swSolidWorks>"#
    )
}

fn compound(stream: &str, data: &[u8]) -> Vec<u8> {
    let mut file = CompoundFile::create_with_version(Version::V3, Cursor::new(vec![])).unwrap();
    file.create_storage("swXmlContents").unwrap();
    file.create_stream(format!("swXmlContents/{stream}"))
        .unwrap()
        .write_all(data)
        .unwrap();
    file.flush().unwrap();
    file.into_inner().into_inner()
}
