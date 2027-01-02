//! What a 3MF project of OrcaSlicer says about its print settings

use std::collections::BTreeSet;

use super::archive::Archive;
use super::text_of;
use crate::error::{ImportError, ImportErrorKind};
use crate::text::check_length;
use crate::xml::{Step, Walk};

const PROJECT_SETTINGS: &str = "Metadata/project_settings.config";
const SLICE_INFO: &str = "Metadata/slice_info.config";

/// The room for both files. Those of large projects have less than one MiB
const MOST_SETTINGS: usize = 16 << 20;

/// The print settings in a project or sliced job of OrcaSlicer, as they are in the file
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProjectSettings {
    /// A JSON object with the settings of the machine, the process and all filaments
    pub json: String,
    /// The filaments that the plates of a sliced job used, counted from 1. Empty before slicing
    pub used_filaments: Vec<u32>,
}

/// Reads the print settings from a `.3mf` or `.gcode.3mf` file of OrcaSlicer
pub fn read_orca_project_settings(data: &[u8]) -> Result<ProjectSettings, ImportError> {
    check_length(data)?;
    let mut archive = Archive::open_within(data, MOST_SETTINGS)?;
    let settings = archive.read(PROJECT_SETTINGS)?;
    let settings = settings
        .ok_or_else(|| ImportError::from(ImportErrorKind::Missing).in_file(PROJECT_SETTINGS))?;
    let json = text_of(&settings).map_err(|e| e.in_file(PROJECT_SETTINGS))?;
    let used_filaments = match archive.read(SLICE_INFO)? {
        Some(info) => text_of(&info)
            .and_then(used_filaments)
            .map_err(|e| e.in_file(SLICE_INFO))?,
        None => Vec::new(),
    };
    Ok(ProjectSettings {
        json: json.into(),
        used_filaments,
    })
}

fn used_filaments(text: &str) -> Result<Vec<u32>, ImportError> {
    let mut used = BTreeSet::new();
    let mut walk = Walk::new(text);
    loop {
        match walk.next()? {
            Step::Open(e) if walk.is_inside(&["config", "plate", "filament"]) => {
                used.extend(e.text("id")?.and_then(|own| own.parse::<u32>().ok()));
            }
            Step::Open(_) | Step::Close { .. } => {}
            Step::End => return Ok(used.into_iter().collect()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write as _};

    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;

    fn read(entries: &[(&str, &[u8])]) -> Result<ProjectSettings, ImportErrorKind> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, body) in entries {
            writer
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(body).unwrap();
        }
        let data = writer.finish().unwrap().into_inner();
        read_orca_project_settings(&data).map_err(|e| e.kind)
    }

    #[test]
    fn reads_the_settings_and_the_filaments_of_all_plates() {
        let with_bom = b"\xef\xbb\xbf{\"layer_height\":\"0.2\"}";
        let info = br#"<config><header/>
            <plate><metadata key="index" value="1"/><filament id="4" used_g="1.5"/></plate>
            <plate><filament id="2"/><filament id="4"/></plate>
            <filament id="9"/></config>"#;
        let json = r#"{"layer_height":"0.2"}"#;
        assert_eq!(
            read(&[(PROJECT_SETTINGS, with_bom), (SLICE_INFO, info)]).unwrap(),
            ProjectSettings {
                json: json.into(),
                used_filaments: vec![2, 4],
            }
        );
        let saved = read(&[(PROJECT_SETTINGS, json.as_bytes())]).unwrap();
        assert_eq!((saved.json.as_str(), saved.used_filaments), (json, vec![]));
    }

    #[test]
    fn rejects_unsafe_names_missing_settings_and_too_much_data() {
        let model: &[u8] = b"<model/>";
        assert!(matches!(
            read(&[("../evil.txt", model), (PROJECT_SETTINGS, b"{}")]),
            Err(ImportErrorKind::BadArchive)
        ));
        assert!(matches!(
            read(&[("3D/3dmodel.model", model)]),
            Err(ImportErrorKind::Missing)
        ));
        let huge = vec![b' '; MOST_SETTINGS + 1];
        assert!(matches!(
            read(&[(PROJECT_SETTINGS, &huge)]),
            Err(ImportErrorKind::TooLong { .. })
        ));
    }
}
