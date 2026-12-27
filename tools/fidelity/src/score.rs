use std::{collections::BTreeMap, fmt::Write};

use crate::{
    exchange::Evidence,
    read::{Paint, Readback},
};
use color_eyre::{Result, eyre::ensure};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Edit {
    pub removed: f64,
    pub common: f64,
    pub fillet_delta: Option<f64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Brep {
    pub valid: bool,
    pub solids: usize,
    pub faces: usize,
    pub shells: usize,
    pub open_shells: usize,
    pub loose_faces: usize,
    pub edge_mm: f64,
    pub vertex_mm: f64,
    pub volume: Option<f64>,
    pub bounds: Vec<[f64; 6]>,
    pub edits: Vec<Option<Edit>>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Oracle {
    pub import: Brep,
    pub reference: f64,
    pub relative_error: Option<f64>,
    pub bounds_mm: f64,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Written {
    pub bytes: usize,
    pub faces: Option<usize>,
    pub faceted_patches: Option<usize>,
    pub readback: Result<Readback, String>,
    pub issues: Vec<String>,
    pub transfers: Vec<Evidence>,
    pub ocp: Option<Result<Oracle, String>>,
    pub cadmpeg: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Source {
    pub mesh: f64,
    pub analytic: Option<f64>,
    pub triangles: usize,
    pub occurrences: usize,
    // older baselines have only the measured colors, the current fixture supplies the reference
    #[serde(default)]
    pub colors: Paint,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Card {
    pub version: u8,
    pub sources: BTreeMap<String, Source>,
    pub rows: BTreeMap<String, Result<Written, String>>,
}

impl Card {
    pub fn compare(&self, old: &Self) -> Result<Vec<String>> {
        ensure!(
            old.version == self.version && !old.rows.is_empty(),
            "incompatible or empty baseline"
        );
        let mut regressions = Vec::new();
        for (id, before) in &old.rows {
            let mut flag = |reason: &str| regressions.push(format!("{id} {reason}"));
            let Some(after) = self.rows.get(id) else {
                flag("missing");
                continue;
            };
            let Ok(a) = after else {
                if before.is_ok() {
                    flag("new refusal");
                }
                continue;
            };
            let Ok(b) = before else {
                continue;
            };
            for issue in &a.issues {
                if !b.issues.contains(issue) {
                    flag(issue);
                }
            }
            match (&a.readback, &b.readback) {
                (Err(_), Ok(_)) => flag("readback"),
                (
                    Ok(Readback::Solid {
                        mesh_error: x,
                        colors: current,
                        ..
                    }),
                    Ok(Readback::Solid {
                        mesh_error: y,
                        colors: previous,
                        ..
                    }),
                ) => {
                    if *x > y + 1e-10 {
                        flag("mesh volume error increased");
                    }
                    let source = &self.sources[id.split_once('/').unwrap().0];
                    if current.len() != previous.len() {
                        flag("color occurrence count changed");
                    }
                    for (i, (old, new)) in previous.iter().zip(current).enumerate() {
                        if let Some(rgb) = source.colors.loss(old, new) {
                            flag(&format!("copy {} lost area of {rgb}", i + 1));
                        }
                    }
                }
                (
                    Ok(Readback::Document { features: x, .. }),
                    Ok(Readback::Document { features: y, .. }),
                ) if x < y => flag("fewer editable features"),
                _ => {}
            }
            if let Some(Ok(previous)) = &b.ocp {
                match &a.ocp {
                    Some(Ok(current)) => {
                        if let (Some(x), Some(y)) =
                            (current.relative_error, previous.relative_error)
                            && x > y + 1e-10
                        {
                            flag("OCP volume error increased");
                        }
                    }
                    _ => flag("OCP result lost"),
                }
            }
            if a.faceted_patches > b.faceted_patches {
                flag("more faceted patches");
            }
            if b.cadmpeg.as_deref() == Some("passed") && a.cadmpeg != b.cadmpeg {
                flag("cadmpeg result lost");
            }
        }
        Ok(regressions)
    }

    pub fn markdown(&self) -> String {
        let mut out = format!(
            "# FerusCAD fidelity scorecard\n\n{} solids and assemblies, one drawing, {} test results. Volumes are in mm³.\n\n",
            self.sources.len(),
            self.rows.len()
        );
        let mut totals = BTreeMap::<&str, [usize; 6]>::new();
        let mut findings = String::new();
        let mut probes = BTreeMap::new();
        for (id, result) in &self.rows {
            let route = id.split_once('/').unwrap().1;
            let counts = totals.entry(route).or_default();
            counts[0] += 1;
            let row = match result {
                Ok(row) => row,
                Err(e) => {
                    let _ = writeln!(
                        findings,
                        "- `{id}` refused. {}",
                        e.lines().next().unwrap_or_default()
                    );
                    continue;
                }
            };
            counts[1] += 1;
            counts[2] += usize::from(row.readback.is_ok());
            let mut notes = row.issues.clone();
            if let Err(e) = &row.readback {
                notes.push(format!("readback failed ({e})"));
            }
            if let Some(probe) = &row.cadmpeg {
                *probes.entry(probe).or_insert(0) += 1;
            }
            if let Some(check) = &row.ocp {
                counts[3] += 1;
                match check {
                    Ok(oracle) => {
                        counts[4] += usize::from(!notes.iter().any(|s| s.starts_with("OCP")));
                        if notes.iter().any(|s| s == "OCP volume")
                            && let (Some(v), Some(error)) =
                                (oracle.import.volume, oracle.relative_error)
                        {
                            notes.push(format!(
                                "{v:.7} vs {:.7}, relative error {error:.3e}",
                                oracle.reference
                            ));
                        }
                    }
                    Err(e) => notes.push(format!("OCP failed ({e})")),
                }
            }
            if !notes.is_empty() {
                counts[5] += 1;
                let _ = writeln!(findings, "- `{id}` {}", notes.join(", "));
            }
        }
        out.push_str("| Route | Cases | Written | Rust read | OCP pass / run | Written with findings |\n|---|---:|---:|---:|---:|---:|\n");
        for (route, [n, w, r, ocp, passed, f]) in totals {
            let checked = if ocp == 0 {
                "—".to_owned()
            } else {
                format!("{passed}/{ocp}")
            };
            let _ = writeln!(out, "| {route} | {n} | {w} | {r} | {checked} | {f} |");
        }
        out.push_str("\nRust reads IGES records and FCStd documents. Only OCP tests their stored solids. Feature recipes require a FreeCAD recompute. OCP pass includes shell, tolerance, volume, placement, cut balance and fillet checks. A dash means no OCP test.\n");
        for (status, n) in probes {
            let _ = writeln!(out, "\ncadmpeg {status} on {n} artifacts.");
        }
        out.push_str("\n## Refusals and findings\n\n");
        if findings.is_empty() {
            out.push_str("None.\n");
        } else {
            out.push_str(&findings);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{Card, Written};
    use crate::{exchange, export::Format, read::Readback};
    use serde_json::json;
    use std::collections::BTreeMap;

    fn measured() -> Card {
        let readback = Readback::Iges {
            solids: 1,
            shells: 1,
            faces: 6,
        };
        let oracle = serde_json::from_value(json!({
            "import": {
                "valid": true, "solids": 1, "faces": 6, "shells": 1, "open_shells": 0,
                "loose_faces": 0, "edge_mm": 1e-7, "vertex_mm": 1e-7, "volume": 480.,
                "bounds": [[0,0,0,10,8,6]],
                "edits": [{"removed": 0.589, "common": 0.589, "fillet_delta": 0.000805}]
            },
            "reference": 480., "relative_error": 0., "bounds_mm": 0.
        }))
        .unwrap();
        let row = Written {
            bytes: 100,
            faces: Some(6),
            faceted_patches: Some(0),
            readback: Ok(readback),
            issues: vec![],
            transfers: vec![],
            cadmpeg: None,
            ocp: Some(Ok(oracle)),
        };
        Card {
            version: 1,
            sources: BTreeMap::new(),
            rows: BTreeMap::from([("block/iges".into(), Ok(row))]),
        }
    }

    #[test]
    fn comparison_keeps_independent_failures() {
        let previous = measured();
        let mut current = measured();
        let row = current
            .rows
            .get_mut("block/iges")
            .unwrap()
            .as_mut()
            .unwrap();
        let oracle = row.ocp.as_mut().unwrap().as_mut().unwrap();
        oracle.relative_error = Some(1e-7);
        row.issues = vec![
            "OCP fillet 1".into(),
            "OCP invalid".into(),
            "silent:color".into(),
        ];
        row.readback = Err("damaged".into());
        assert_eq!(
            current.compare(&previous).unwrap(),
            [
                "block/iges OCP fillet 1",
                "block/iges OCP invalid",
                "block/iges silent:color",
                "block/iges readback",
                "block/iges OCP volume error increased"
            ]
        );
        current
            .rows
            .insert("block/iges".into(), Err("too thin".into()));
        assert_eq!(
            current.compare(&previous).unwrap(),
            ["block/iges new refusal"]
        );
    }

    #[test]
    fn an_unreported_face_color_loss_is_distinct_from_a_declared_one() {
        for (outcome, expected) in [
            ("preserved", vec!["color", "silent:color"]),
            ("unsupported", vec!["color"]),
        ] {
            let evidence = serde_json::from_value(json!({
                "item": "body-1", "property": "color", "origin": "imported",
                "outcome": outcome, "reason": "test"
            }))
            .unwrap();
            let mut issues = vec!["color".into()];
            exchange::audit_readback(Format::Glb, &[evidence], &mut issues);
            assert_eq!(issues, expected);
        }
    }
}
