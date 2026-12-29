//! One decoded file per worker, with versioned JSON messages and separate binary buffers

#[cfg(feature = "model")]
mod model;

// keep feruscad-exchange non-optional so `site/build-convert.sh --no-default-features` stays unchanged
#[cfg(all(feature = "model", not(feature = "cadmpeg")))]
use feruscad_exchange as _;

#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
use feruscad_exchange::{
    Exchange, ExchangeError, FileUnit, Inputs, Limits, Policy, Refusal, Report, Selection, Session,
    SvgLook, Target, supported_formats,
};
#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
use feruscad_kernel::Limit;
#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
use serde::{Deserialize, Serialize};
#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
use serde_json::json;

// the CLI file reader caps each file before exchange sees it
#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
const CLI_INPUT: usize = 64 << 20;
#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
const MAX_INPUT: usize = 25 * 1024 * 1024;
#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
const MAX_EXPANDED: usize = 128 * 1024 * 1024;
#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
const MAX_OUTPUT: usize = 64 * 1024 * 1024;
#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
const MAX_TRIANGLES: usize = 500_000;

#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Unit {
    Um,
    Mm,
    Cm,
    M,
    In,
    Ft,
}

#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
impl From<Unit> for FileUnit {
    fn from(unit: Unit) -> Self {
        match unit {
            Unit::Um => Self::Micron,
            Unit::Mm => Self::Millimeter,
            Unit::Cm => Self::Centimeter,
            Unit::M => Self::Meter,
            Unit::In => Self::Inch,
            Unit::Ft => Self::Foot,
        }
    }
}

// internally tagged unit variants silently ignore extra fields, so use empty structs
#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
#[derive(Deserialize)]
#[serde(tag = "format", rename_all = "lowercase", deny_unknown_fields)]
enum Output {
    #[serde(rename = "3mf")]
    Threemf {},
    Obj {},
    Glb {},
    Stl {},
    Step {},
    Ipt {},
    Xt {},
    Xb {},
    Iges {},
    Fcstd {},
    Dxf {},
    Svg {
        #[serde(default)]
        look: Look,
    },
}

#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Look {
    #[default]
    Cut,
    Picture,
}

#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
impl From<Output> for Target {
    fn from(output: Output) -> Self {
        match output {
            Output::Threemf {} => Self::Threemf,
            Output::Obj {} => Self::Obj,
            Output::Glb {} => Self::Glb,
            Output::Stl {} => Self::StlBinary,
            Output::Step {} => Self::Step,
            Output::Ipt {} => Self::Ipt,
            Output::Xt {} => Self::Xt,
            Output::Xb {} => Self::Xb,
            Output::Iges {} => Self::Iges,
            Output::Fcstd {} => Self::Fcstd,
            Output::Dxf {} => Self::Dxf,
            Output::Svg { look: Look::Cut } => Self::Svg(SvgLook::Cut),
            Output::Svg {
                look: Look::Picture,
            } => Self::Svg(SvgLook::Picture),
        }
    }
}

#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
#[derive(Deserialize)]
#[serde(
    tag = "kind",
    content = "ids",
    rename_all = "lowercase",
    deny_unknown_fields
)]
enum Scope {
    Whole,
    Subset(Vec<String>),
}

/// What a written conversion returns next to the download
#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Preview {
    /// A file the page can draw, for a target that it cannot draw itself
    #[default]
    Auto,
    /// Only the download, without the time and memory of a second conversion
    None,
}

#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Job {
    handle: u32,
    selection: Scope,
    target: Output,
    #[serde(default)]
    allow_repairs: bool,
    #[serde(default)]
    preview: Preview,
}

#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Bounds {
    input_bytes: Option<usize>,
    expanded_bytes: Option<usize>,
    triangles: Option<usize>,
}

#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
impl Bounds {
    fn limits(self) -> Limits {
        let triangles = self.triangles.unwrap_or(MAX_TRIANGLES).min(MAX_TRIANGLES);
        let mut limits = Limits {
            input_bytes: self.input_bytes.unwrap_or(MAX_INPUT).min(MAX_INPUT),
            expanded_bytes: self
                .expanded_bytes
                .unwrap_or(MAX_EXPANDED)
                .min(MAX_EXPANDED),
            output_bytes: MAX_OUTPUT,
            triangles,
            encoded_triangles: triangles,
            ..Limits::default()
        };
        limits.budget.triangles = Some(triangles);
        limits
    }
}

#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Init {},
    Open {
        name: String,
        unit: Option<Unit>,
        #[serde(default)]
        limits: Bounds,
    },
    Plan(Job),
    Convert(Job),
    Close {
        handle: u32,
    },
}

#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum OpenLimit {
    BrowserInput,
    BrowserTriangles,
    Shared,
}

#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
impl OpenLimit {
    fn classify(error: &ExchangeError, bytes: usize, input_limit: usize) -> Option<Self> {
        match error {
            ExchangeError::Budget(Limit::Triangles) => Some(Self::BrowserTriangles),
            ExchangeError::Refused(Refusal::LimitExceeded)
                if bytes > input_limit && bytes <= CLI_INPUT =>
            {
                Some(Self::BrowserInput)
            }
            ExchangeError::Refused(Refusal::LimitExceeded)
            | ExchangeError::InvalidSource {
                reason: Refusal::LimitExceeded,
                ..
            } => Some(Self::Shared),
            _ => None,
        }
    }
}

#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
#[derive(Default)]
struct Reply {
    json: Vec<u8>,
    artifact: Vec<u8>,
    preview: Vec<u8>,
}

#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
impl Reply {
    fn open_refused(error: ExchangeError, bytes: usize, input_limit: usize) -> Self {
        let limit = OpenLimit::classify(&error, bytes, input_limit);
        let message = error.to_string();
        let report = Report::refused(None, None, None, error);
        Self::data(json!({"report": report, "message": message, "open_limit": limit}))
    }

    fn data(value: impl Serialize) -> Self {
        Self {
            json: serde_json::to_vec(&value).expect("exchange data is JSON"),
            ..Self::default()
        }
    }

    fn refused(
        session: Option<&Session>,
        job: Option<(Selection, Target)>,
        error: ExchangeError,
    ) -> Self {
        let message = error.to_string();
        let (selection, target) = job.unzip();
        let report = Report::refused(session.map(Session::inspect), selection, target, error);
        Self::data(json!({"report": report, "message": message}))
    }
}

#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
#[derive(Default)]
struct Worker {
    generation: u32,
    session: Option<Session>,
}

#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
impl Worker {
    fn dispatch(&mut self, request: &[u8], input: &[u8]) -> Reply {
        let request = match serde_json::from_slice(request) {
            Ok(request) => request,
            Err(error) => return Reply::data(json!({"error":error.to_string()})),
        };
        match request {
            Request::Init {} => Reply::data(json!({
                "formats": supported_formats(),
                "input_bytes": MAX_INPUT,
                "cli_input_bytes": CLI_INPUT,
                "expanded_bytes": MAX_EXPANDED,
                "triangles": MAX_TRIANGLES
            })),
            Request::Open { name, unit, limits } => {
                self.session = None;
                let mut inputs = Inputs::new(&name, input);
                inputs.unit = unit.map(FileUnit::from);
                let limits = limits.limits();
                let input_limit = limits.input_bytes;
                match Exchange::open(inputs, limits) {
                    Ok(session) => {
                        self.generation += 1;
                        let reply = Reply::data(
                            json!({"handle":self.generation,"inventory":session.inspect()}),
                        );
                        self.session = Some(session);
                        reply
                    }
                    Err(error) => Reply::open_refused(error, input.len(), input_limit),
                }
            }
            Request::Plan(job) => self.run(job, false),
            Request::Convert(job) => self.run(job, true),
            Request::Close { handle } => {
                if handle != self.generation || self.session.take().is_none() {
                    return Reply::refused(None, None, Refusal::WrongSession.into());
                }
                Reply::data(json!({"closed":handle}))
            }
        }
    }

    fn run(&self, job: Job, execute: bool) -> Reply {
        let selection = match job.selection {
            Scope::Whole => Selection::Whole,
            Scope::Subset(ids) => Selection::Subset(ids),
        };
        let target = job.target.into();
        let policy = if job.allow_repairs {
            Policy::AllowRepairs
        } else {
            Policy::Standard
        };
        let Some(session) = self
            .session
            .as_ref()
            .filter(|_| job.handle == self.generation)
        else {
            return Reply::refused(
                None,
                Some((selection, target)),
                Refusal::WrongSession.into(),
            );
        };
        let refuse =
            |error| Reply::refused(Some(session), Some((selection.clone(), target)), error);
        let plan = session
            .select(selection.clone())
            .and_then(|s| session.plan(s, target, policy));
        let plan = match plan {
            Ok(plan) => plan,
            Err(error) => return refuse(error.into()),
        };
        if !execute {
            return Reply::data(json!({"report":plan.report()}));
        }
        let mut artifact = Vec::new();
        match plan.execute(&mut artifact, |_| {}) {
            Ok(done) => {
                let report = done.report();
                let shown = match job.preview {
                    Preview::Auto => preview(target, &artifact),
                    Preview::None => Ok(None),
                };
                let mut reply = match shown {
                    Ok(Some((format, bytes))) => Reply {
                        preview: bytes,
                        ..Reply::data(json!({"report":report, "preview_format":format.format()}))
                    },
                    Ok(None) => Reply::data(json!({"report":report})),
                    Err(error) => {
                        Reply::data(json!({"report":report,"preview_error":error.to_string()}))
                    }
                };
                reply.artifact = artifact;
                reply
            }
            Err(error) => refuse(error),
        }
    }
}

// derive the preview from the checked output so it includes only exported geometry
#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
fn preview(output: Target, bytes: &[u8]) -> Result<Option<(Target, Vec<u8>)>, ExchangeError> {
    let (file, unit, target) = match output {
        Target::Dxf => ("preview.dxf", None, Target::Svg(SvgLook::Picture)),
        Target::Threemf => ("preview.3mf", None, Target::Glb),
        Target::Obj => ("preview.obj", Some(FileUnit::Millimeter), Target::StlBinary),
        Target::Step => ("preview.step", None, Target::Glb),
        Target::Ipt => ("preview.ipt", None, Target::Glb),
        Target::Xt => ("preview.x_t", None, Target::Glb),
        Target::Xb => ("preview.x_b", None, Target::Glb),
        Target::Iges => ("preview.iges", None, Target::Glb),
        Target::Fcstd => ("preview.fcstd", None, Target::Glb),
        Target::Glb | Target::StlBinary | Target::Svg(_) => return Ok(None),
    };
    if bytes.len() > MAX_INPUT {
        return Err(Refusal::InvalidInput {
            message: "output exceeds the 25 MiB browser preview limit; download the converted file directly"
                .into(),
        }
        .into());
    }
    let mut inputs = Inputs::new(file, bytes);
    inputs.unit = unit;
    let session = Exchange::open(inputs, Bounds::default().limits())?;
    let selected = session.select(Selection::Whole)?;
    let plan = session.plan(selected, target, Policy::Standard)?;
    let mut buffer = Vec::new();
    plan.execute(&mut buffer, |_| {})?;
    Ok(Some((target, buffer)))
}

// only the three exported symbol names need the unsafe attribute
#[cfg(any(not(feature = "model"), feature = "cadmpeg"))]
#[allow(unsafe_code)]
mod abi {
    use super::{Reply, Worker};
    use serde_json::json;
    use std::cell::RefCell;
    use std::mem;

    #[derive(Default)]
    struct State {
        worker: Worker,
        request: Vec<u8>,
        reply: Reply,
    }

    thread_local! {
        static STATE: RefCell<State> = RefCell::default();
    }

    // the host writes JSON then file bytes into this allocation until dispatch
    #[unsafe(no_mangle)]
    extern "C" fn reserve_v1(size: usize) -> *mut u8 {
        STATE.with_borrow_mut(|state| {
            state.reply = Reply::default();
            state.request.resize(size, 0);
            state.request.as_mut_ptr()
        })
    }

    #[unsafe(no_mangle)]
    extern "C" fn dispatch_v1(json_size: usize) {
        STATE.with_borrow_mut(|state| {
            let bytes = mem::take(&mut state.request);
            state.reply = match bytes.split_at_checked(json_size) {
                Some((request, input)) => state.worker.dispatch(request, input),
                None => {
                    Reply::data(json!({"error": "JSON length exceeds the reserved request buffer"}))
                }
            };
        });
    }

    // borrowed until the next request, low 32 bits address and high 32 bits length
    #[unsafe(no_mangle)]
    extern "C" fn read_v1(index: u32) -> u64 {
        STATE.with_borrow(|state| {
            let bytes = match index {
                0 => &state.reply.json,
                1 => &state.reply.artifact,
                2 => &state.reply.preview,
                _ => return 0,
            };
            ((bytes.len() as u64) << 32) | bytes.as_ptr() as u64
        })
    }
}

#[cfg(all(test, any(not(feature = "model"), feature = "cadmpeg")))]
mod test_support;

#[cfg(all(test, any(not(feature = "model"), feature = "cadmpeg")))]
mod tests {
    #[cfg(feature = "cadmpeg")]
    use super::test_support::inventor;
    use super::test_support::solidworks;
    use super::*;
    use serde_json::Value;

    fn call(worker: &mut Worker, request: Value, input: &[u8]) -> Value {
        let reply = worker.dispatch(&serde_json::to_vec(&request).unwrap(), input);
        assert!(reply.artifact.is_empty());
        serde_json::from_slice(&reply.json).unwrap()
    }

    #[test]
    fn browser_exposes_the_linked_exchange_readers_and_writers() {
        let init = call(&mut Worker::default(), json!({"op":"init"}), &[]);
        assert_eq!(init["formats"], json!(supported_formats()));
        let formats = init["formats"].as_array().unwrap();
        for source in ["step", "sldprt"] {
            let pair = formats.iter().find(|p| p["source"] == source).unwrap();
            assert!(pair["targets"].as_array().unwrap().contains(&json!("glb")));
        }
        #[cfg(feature = "cadmpeg")]
        for source in ["step", "sldprt", "ipt", "iam", "f3d", "f3z"] {
            let pair = formats.iter().find(|p| p["source"] == source).unwrap();
            assert!(pair["targets"].as_array().unwrap().contains(&json!("ipt")));
        }
    }

    #[test]
    fn unexpected_options_are_rejected_before_planning() {
        let mut worker = Worker::default();
        for request in [
            json!({"op":"init","extra":true}),
            json!({"op":"plan","handle":1,"selection":{"kind":"whole"},
                "target":{"format":"ipt","extra":true}}),
        ] {
            let reply = call(&mut worker, request, &[]);
            assert!(
                reply["error"]
                    .as_str()
                    .unwrap()
                    .contains("unknown field `extra`")
            );
        }
    }

    fn open_plate(worker: &mut Worker, format: &str, bytes: &[u8]) -> Value {
        let open = json!({"op":"open","name":format!("plate.{format}")});
        let file = call(worker, open, bytes);
        assert_eq!(file["inventory"]["format"], format, "{file}");
        assert_eq!(file["inventory"]["occurrences"]["known"], 1);
        file["handle"].clone()
    }

    fn convert_plate(worker: &mut Worker, handle: &Value, format: &str) -> Vec<u8> {
        let mut job = json!({"op":"plan","handle":handle,
            "selection":{"kind":"whole"},"target":{"format":format}});
        let plan = call(worker, job.clone(), &[]);
        assert_eq!(plan["report"]["status"], "planned", "{plan}");
        job["op"] = "convert".into();
        let reply = worker.dispatch(&serde_json::to_vec(&job).unwrap(), &[]);
        let data: Value = serde_json::from_slice(&reply.json).unwrap();
        let report = &data["report"];
        assert_eq!(report["status"], "written", "{data}");
        assert_eq!(report["target"]["format"], format);
        assert_eq!(report["checks"]["output_readback"], "passed");
        assert!(!reply.artifact.is_empty());
        if format == "ipt" {
            assert_eq!(report["target"]["geometry"], "fixed_imported_brep");
            assert_eq!(report["target"]["editable_timeline"], false);
            assert_eq!(report["target"]["native_inventor_runs"], 0);
        }
        assert!(data.get("preview_error").is_none(), "{data}");
        match format {
            "stl" => {
                assert!(reply.preview.is_empty());
                assert_eq!(reply.artifact.len(), 84 + 50 * 12);
            }
            "glb" => {
                assert!(reply.preview.is_empty());
                assert!(reply.artifact.starts_with(b"glTF"));
            }
            _ => {
                assert_eq!(data["preview_format"], "glb");
                assert!(reply.preview.starts_with(b"glTF"));
                assert_eq!(
                    scene(&reply.preview).1["meshes"].as_array().unwrap().len(),
                    1
                );
            }
        }
        reply.artifact
    }

    #[test]
    fn solidworks_plate_round_trips_through_step() {
        let mut worker = Worker::default();
        let plate = open_plate(&mut worker, "sldprt", &solidworks::plate());
        for target in ["glb", "stl", "3mf"] {
            convert_plate(&mut worker, &plate, target);
        }
        let step = convert_plate(&mut worker, &plate, "step");
        let plate = open_plate(&mut worker, "step", &step);
        convert_plate(&mut worker, &plate, "glb");
    }

    #[cfg(feature = "cadmpeg")]
    #[test]
    fn step_plate_round_trips_through_fixed_inventor() {
        let mut worker = Worker::default();
        let plate = open_plate(&mut worker, "sldprt", &solidworks::plate());
        let step = convert_plate(&mut worker, &plate, "step");
        let plate = open_plate(&mut worker, "step", &step);
        let ipt = convert_plate(&mut worker, &plate, "ipt");
        let plate = open_plate(&mut worker, "ipt", &ipt);
        for target in ["step", "glb", "stl", "3mf"] {
            convert_plate(&mut worker, &plate, target);
        }
    }

    #[cfg(feature = "cadmpeg")]
    #[test]
    fn assemblies_name_missing_siblings_and_leave_no_session() {
        let iam = inventor::assembly(&[
            ("pin.ipt", "pin", inventor::IDENTITY),
            ("plate.ipt", "plate", inventor::IDENTITY),
        ]);
        let sldasm = solidworks::assembly(&[
            ("pin.sldprt", solidworks::STILL),
            ("plate.sldprt", solidworks::STILL),
        ]);
        let mut worker = Worker::default();
        for (name, bytes, missing) in [
            ("frame.iam", iam, &["pin.ipt", "plate.ipt"][..]),
            ("frame.sldasm", sldasm, &["pin.sldprt", "plate.sldprt"][..]),
        ] {
            let data = call(&mut worker, json!({"op":"open","name":name}), &bytes);
            assert_eq!(data["report"]["code"], "missing_members", "{data}");
            assert_eq!(data["report"]["members"], json!(missing), "{data}");
            assert!(
                data["message"]
                    .as_str()
                    .unwrap()
                    .contains(&missing.join(", ")),
                "{data}"
            );
            assert!(data.get("handle").is_none() && worker.session.is_none());
        }
    }

    #[test]
    fn stale_jobs_and_closes_cannot_use_the_next_file() {
        let mut worker = Worker::default();
        let motor = include_bytes!("../../feruscad/tests/samples/motor.step");
        let open = json!({"op":"open","name":"motor.step"});
        let first = call(&mut worker, open.clone(), motor);
        assert_eq!(first["inventory"]["definitions"]["known"], 2);
        let second = call(&mut worker, open, motor);
        let mut job = json!({"op":"convert","handle":first["handle"],"selection":{"kind":"whole"},"target":{"format":"stl"}});
        assert_eq!(
            call(&mut worker, job.clone(), &[])["report"]["code"],
            "wrong_session"
        );
        let close = |file: &Value| json!({"op":"close","handle":file["handle"]});
        assert_eq!(
            call(&mut worker, close(&first), &[])["report"]["code"],
            "wrong_session"
        );
        job["handle"] = second["handle"].clone();
        let done = worker.dispatch(&serde_json::to_vec(&job).unwrap(), &[]);
        let n = u32::from_le_bytes(done.artifact[80..84].try_into().unwrap()) as usize;
        assert!(n > 0);
        assert_eq!(done.artifact.len(), 84 + 50 * n);
        assert_eq!(
            call(&mut worker, close(&second), &[])["closed"],
            second["handle"]
        );
        assert_eq!(
            call(&mut worker, job, &[])["report"]["code"],
            "wrong_session"
        );
    }

    #[test]
    fn mesh_previews_use_the_written_selection_and_keep_the_download() {
        let mut worker = Worker::default();
        let motor = include_bytes!("../../feruscad/tests/samples/motor.step");
        let file = call(&mut worker, json!({"op":"open","name":"motor.step"}), motor);
        for (target, preview) in [("3mf", "glb"), ("obj", "stl")] {
            let request = json!({"op":"convert","handle":file["handle"],
                "selection":{"kind":"subset","ids":["body-2"]},"target":{"format":target}});
            let reply = worker.dispatch(&serde_json::to_vec(&request).unwrap(), &[]);
            let data: Value = serde_json::from_slice(&reply.json).unwrap();
            assert_eq!(data["report"]["status"], "written", "{data}");
            assert_eq!(data["report"]["target"]["format"], target);
            assert_eq!(data["preview_format"], preview, "{data}");
            if target == "3mf" {
                assert!(reply.artifact.starts_with(b"PK"));
                assert!(reply.preview.starts_with(b"glTF"));
            } else {
                assert!(reply.artifact.starts_with(b"# FerusCAD"));
                let count = u32::from_le_bytes(reply.preview[80..84].try_into().unwrap());
                let faces = std::str::from_utf8(&reply.artifact)
                    .unwrap()
                    .matches("\nf ")
                    .count();
                assert!(faces > 0);
                assert_eq!(count as usize, faces);
            }
        }
    }

    #[test]
    fn solid_formats_open_again_and_show_a_scene_of_the_download() {
        let mut worker = Worker::default();
        let motor = include_bytes!("../../feruscad/tests/samples/motor.step");
        for target in ["step", "xt", "xb", "iges", "fcstd"] {
            let file = call(&mut worker, json!({"op":"open","name":"motor.step"}), motor);
            let request = json!({"op":"convert","handle":file["handle"],
                "selection":{"kind":"whole"},"target":{"format":target}});
            let reply = worker.dispatch(&serde_json::to_vec(&request).unwrap(), &[]);
            let data: Value = serde_json::from_slice(&reply.json).unwrap();
            assert_eq!(data["report"]["status"], "written", "{data}");
            assert_eq!(data["preview_format"], "glb", "{data}");
            assert!(reply.preview.starts_with(b"glTF"));
            let open = json!({"op":"open","name":"download"});
            let again = call(&mut worker, open, &reply.artifact);
            assert_eq!(again["inventory"]["format"], target);
            assert_eq!(again["inventory"]["occurrences"]["known"], 2);
        }
    }

    #[test]
    fn an_export_without_a_preview_returns_the_same_download_and_report() {
        let mut worker = Worker::default();
        let motor = include_bytes!("../../feruscad/tests/samples/motor.step");
        let file = call(&mut worker, json!({"op":"open","name":"motor.step"}), motor);
        for target in ["3mf", "obj"] {
            let mut request = json!({"op":"convert","handle":file["handle"],
                "selection":{"kind":"whole"},"target":{"format":target}});
            let mut run = |preview: Option<&str>| {
                if let Some(preview) = preview {
                    request["preview"] = preview.into();
                }
                let reply = worker.dispatch(&serde_json::to_vec(&request).unwrap(), &[]);
                let data: Value = serde_json::from_slice(&reply.json).unwrap();
                (reply, data)
            };
            let (full, full_data) = run(None);
            assert!(!full.preview.is_empty());
            let (auto, auto_data) = run(Some("auto"));
            assert_eq!(auto_data, full_data);
            assert!(auto.preview == full.preview && auto.artifact == full.artifact);
            let (light, light_data) = run(Some("none"));
            assert_eq!(light_data, json!({"report": full_data["report"]}));
            assert_eq!(light_data["report"]["status"], "written");
            assert!(light.artifact == full.artifact);
            assert!(light.preview.is_empty());
            let (_, unknown) = run(Some("small"));
            assert!(unknown["error"].as_str().unwrap().contains("small"));
        }
    }

    fn scene(glb: &[u8]) -> (usize, Value) {
        let end = 20 + u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        (end, serde_json::from_slice(&glb[20..end]).unwrap())
    }

    #[test]
    fn a_preview_stores_each_repeated_mesh_once() {
        let mut worker = Worker::default();
        let motor = include_bytes!("../../feruscad/tests/samples/motor.step");
        let mut convert = |name: &str, input: &[u8], target: &str| {
            let file = call(&mut worker, json!({"op":"open","name":name}), input);
            let request = json!({"op":"convert","handle":file["handle"],
                "selection":{"kind":"whole"},"target":{"format":target}});
            let reply = worker.dispatch(&serde_json::to_vec(&request).unwrap(), &[]);
            let data: Value = serde_json::from_slice(&reply.json).unwrap();
            assert_eq!(data["report"]["status"], "written", "{data}");
            reply
        };
        let one = convert("motor.step", motor, "glb").artifact;
        // forty more nodes for the first part
        let (end, mut file) = scene(&one);
        let nodes = file["nodes"].as_array_mut().unwrap();
        let copy = nodes.iter().find(|n| n["mesh"] == 0).unwrap().clone();
        for i in 1..=40 {
            let mut copy = copy.clone();
            copy["translation"] = json!([0.1 * f64::from(i), 0., 0.]);
            nodes.push(copy);
        }
        let last = nodes.len();
        let children = nodes[0]["children"].as_array_mut().unwrap();
        children.extend((last - 40..last).map(Value::from));
        let mut text = serde_json::to_vec(&file).unwrap();
        text.resize(text.len().next_multiple_of(4), b' ');
        let mut many = one[..20].to_vec();
        many[12..16].copy_from_slice(&(text.len() as u32).to_le_bytes());
        many.extend(text);
        many.extend(&one[end..]);
        let size = many.len() as u32;
        many[8..12].copy_from_slice(&size.to_le_bytes());

        let single = convert("one.glb", &one, "3mf").preview;
        let shared = convert("many.glb", &many, "3mf").preview;
        let (single_end, single_scene) = scene(&single);
        let (shared_end, shared_scene) = scene(&shared);
        let placed = |scene: &Value| {
            let nodes = scene["nodes"].as_array().unwrap();
            nodes.iter().filter(|n| n.get("mesh").is_some()).count()
        };
        assert_eq!((placed(&single_scene), placed(&shared_scene)), (2, 42));
        assert_eq!(shared_scene["meshes"].as_array().unwrap().len(), 2);
        // the same corners and triangles, so the copies add only their nodes
        assert!(single[single_end..] == shared[shared_end..]);
    }

    #[test]
    fn callers_can_only_lower_the_browser_limits() {
        let limits = Bounds {
            input_bytes: Some(usize::MAX),
            expanded_bytes: Some(usize::MAX),
            triangles: Some(usize::MAX),
        }
        .limits();
        assert_eq!(
            (
                limits.input_bytes,
                limits.expanded_bytes,
                limits.triangles,
                limits.encoded_triangles
            ),
            (26_214_400, 134_217_728, 500_000, 500_000)
        );
        let mut worker = Worker::default();
        let request = json!({"op":"open","name":"test","limits":{"input_bytes":2}});
        assert_eq!(
            call(&mut worker, request, b"abc")["report"]["code"],
            "limit_exceeded"
        );
    }

    #[cfg(feature = "cadmpeg")]
    #[test]
    fn compound_files_below_input_limit_use_their_own_unpacked_allowance() {
        use cfb::CompoundFile;
        use flate2::{Compression, write::ZlibEncoder};
        use std::io::{Cursor, Read, Write};

        let mut worker = Worker::default();
        let sldprt = test_support::solidworks::plate();
        let opened = call(
            &mut worker,
            json!({"op":"open","name":"plate.sldprt"}),
            &sldprt,
        );
        let converted = worker.dispatch(
            &serde_json::to_vec(&json!({
                "op": "convert",
                "handle": opened["handle"],
                "selection": {"kind": "whole"},
                "target": {"format": "ipt"},
                "preview": "none"
            }))
            .unwrap(),
            &[],
        );
        let ipt = converted.artifact;

        // pad an ignored stream so unpacked bytes exceed 25 MiB while file bytes stay small
        let mut cfb = CompoundFile::open(Cursor::new(ipt)).unwrap();
        let bulk_path = cfb
            .walk()
            .find_map(|e| {
                let p = e.path().to_string_lossy().into_owned();
                (e.is_stream() && p.starts_with("/RSeStorage/B") && p != "/RSeStorage/B0")
                    .then_some(p)
            })
            .unwrap();
        let mut header = Vec::new();
        cfb.open_stream(&bulk_path)
            .unwrap()
            .read_to_end(&mut header)
            .unwrap();
        let pad = |mut cfb: CompoundFile<Cursor<Vec<u8>>>, mib| {
            let mut packed = header[..17].to_vec();
            packed.push(1);
            let mut encoder = ZlibEncoder::new(&mut packed, Compression::fast());
            let chunk = vec![0u8; 1 << 20];
            for _ in 0..mib {
                encoder.write_all(&chunk).unwrap();
            }
            encoder.finish().unwrap();
            cfb.open_stream(&bulk_path).unwrap().set_len(0).unwrap();
            cfb.open_stream(&bulk_path)
                .unwrap()
                .write_all(&packed)
                .unwrap();
            cfb.flush().unwrap();
            cfb.into_inner().into_inner()
        };
        let padded = pad(cfb, 26);
        assert!(padded.len() < MAX_INPUT);

        // opens with default browser limits (25 MiB file, 128 MiB unpacked)
        let ok = call(
            &mut worker,
            json!({"op":"open","name":"padded.ipt"}),
            &padded,
        );
        assert_eq!(ok["inventory"]["format"], "ipt", "{ok}");
        assert_eq!(ok["inventory"]["definitions"]["known"], 1);

        // refused when expanded_bytes is lowered below the 26 MiB unpacked stream
        let refused = call(
            &mut worker,
            json!({"op":"open","name":"padded.ipt","limits":{"expanded_bytes": 10 * 1024 * 1024}}),
            &padded,
        );
        assert_eq!(refused["report"]["code"], "limit_exceeded", "{refused}");
        let oversized = pad(CompoundFile::open(Cursor::new(padded)).unwrap(), 129);
        assert!(oversized.len() < MAX_INPUT);
        let refused = call(
            &mut worker,
            json!({"op":"open","name":"oversized.ipt"}),
            &oversized,
        );
        assert_eq!(refused["report"]["code"], "limit_exceeded", "{refused}");
        assert_eq!(refused["open_limit"], "shared");
    }

    #[test]
    fn assemblies_distinguish_missing_members_from_other_refusals() {
        let mut worker = Worker::default();
        #[cfg(feature = "cadmpeg")]
        {
            let iam = test_support::inventor::assembly(&[(
                "pin.ipt",
                "pin",
                test_support::inventor::IDENTITY,
            )]);
            let missing_iam = call(&mut worker, json!({"op":"open","name":"frame.iam"}), &iam);
            assert_eq!(missing_iam["report"]["code"], "missing_members");
            assert_eq!(missing_iam["report"]["members"], json!(["pin.ipt"]));
        }

        let sldasm =
            test_support::solidworks::assembly(&[("pin.sldprt", test_support::solidworks::STILL)]);
        let missing_sw = call(
            &mut worker,
            json!({"op":"open","name":"frame.sldasm"}),
            &sldasm,
        );
        assert_eq!(missing_sw["report"]["code"], "missing_members");
        assert_eq!(missing_sw["report"]["members"], json!(["pin.sldprt"]));

        let virtual_sw = test_support::solidworks::assembly_with_attrs(&[(
            "pin.sldprt",
            test_support::solidworks::STILL,
            r#" swIsVirtualComponent="YES""#,
        )]);
        let bad_sw = call(
            &mut worker,
            json!({"op":"open","name":"virtual.sldasm"}),
            &virtual_sw,
        );
        assert_eq!(bad_sw["report"]["code"], "invalid_input");
        assert!(bad_sw["message"].as_str().unwrap().contains("virtual"));
    }

    #[test]
    fn lowered_input_limit_classifies_as_browser_input() {
        let mut worker = Worker::default();
        let data = vec![b' '; 2048];
        let refused = call(
            &mut worker,
            json!({"op":"open","name":"part.step","limits":{"input_bytes": 1000}}),
            &data,
        );
        assert_eq!(refused["report"]["code"], "limit_exceeded", "{refused}");
        assert_eq!(refused["open_limit"], "browser_input", "{refused}");
    }

    #[test]
    fn bounds_apply_lowered_triangles_and_cap_output_bytes() {
        let defaults = Bounds::default().limits();
        assert_eq!(defaults.output_bytes, MAX_OUTPUT);
        let lowered = Bounds {
            triangles: Some(10),
            ..Bounds::default()
        }
        .limits();
        assert_eq!(
            (
                lowered.triangles,
                lowered.encoded_triangles,
                lowered.budget.triangles,
                lowered.output_bytes,
            ),
            (10, 10, Some(10), MAX_OUTPUT)
        );

        // a 12-triangle box is refused at open when limits.triangles is lowered to 10
        let mut worker = Worker::default();
        let sldprt = solidworks::plate();
        let refused = call(
            &mut worker,
            json!({"op":"open","name":"plate.sldprt","limits":{"triangles": 10}}),
            &sldprt,
        );
        assert_eq!(refused["report"]["code"], "limit_exceeded", "{refused}");
        assert_eq!(refused["open_limit"], "browser_triangles", "{refused}");
    }

    #[test]
    fn preview_handles_artifacts_above_input_limit_cleanly() {
        let oversized = vec![b' '; MAX_INPUT + 1];
        // native preview formats skip re-parsing regardless of size
        assert!(preview(Target::Glb, &oversized).unwrap().is_none());
        assert!(preview(Target::StlBinary, &oversized).unwrap().is_none());
        // derived formats return a clear non-LimitExceeded preview error
        for target in [Target::Obj, Target::Step] {
            let err = preview(target, &oversized).unwrap_err();
            assert!(
                !matches!(err, ExchangeError::Refused(Refusal::LimitExceeded)),
                "{err:?}"
            );
            assert!(err.to_string().contains("25 MiB"), "{err}");
        }
    }

    #[test]
    fn worker_rejects_wrapping_glb_and_3mf_zip_bomb() {
        use flate2::{Compression, Crc, write::DeflateEncoder};
        use std::io::Write;

        let mut worker = Worker::default();
        // GLB with 32-bit wrapping accessor span (count=17_043_522, stride=252, VEC3, len=20_000_000)
        let text = concat!(
            r#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":20000000}],"#,
            r#""bufferViews":[{"buffer":0,"byteLength":20000000,"byteStride":252}],"#,
            r#""accessors":[{"bufferView":0,"componentType":5126,"count":17043522,"type":"VEC3"}],"#,
            r#""meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"#,
            r#""nodes":[{"mesh":0}]}"#
        );
        let text_len = text.len().next_multiple_of(4);
        let body_len = 20_000_000usize;
        let mut glb = Vec::with_capacity(28 + text_len + body_len);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&((28 + text_len + body_len) as u32).to_le_bytes());
        glb.extend_from_slice(&(text_len as u32).to_le_bytes());
        glb.extend_from_slice(b"JSON");
        glb.extend_from_slice(text.as_bytes());
        glb.resize(20 + text_len, b' ');
        glb.extend_from_slice(&(body_len as u32).to_le_bytes());
        glb.extend_from_slice(b"BIN\0");
        glb.resize(28 + text_len + body_len, 0);
        let reply = call(&mut worker, json!({"op":"open","name":"wrap.glb"}), &glb);
        assert_eq!(reply["report"]["code"], "invalid_input", "{reply}");

        // small compressed 3MF ZIP expanding beyond a tight expanded_bytes limit
        let pad = " ".repeat(2 << 20);
        let model = format!(
            "<?xml version=\"1.0\"?>\n\
             <model unit=\"millimeter\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\
             <!--{pad}--><resources/><build/></model>"
        );
        let rels = concat!(
            r#"<Relationships><Relationship Id="a" "#,
            r#"Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" "#,
            r#"Target="/3D/3dmodel.model"/></Relationships>"#
        );
        let mut bomb = Vec::new();
        let mut central = Vec::new();
        let entries = [
            ("_rels/.rels", rels.as_bytes()),
            ("3D/3dmodel.model", model.as_bytes()),
        ];
        for (name, raw) in entries {
            let offset = bomb.len() as u32;
            let mut crc = Crc::new();
            crc.update(raw);
            let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
            encoder.write_all(raw).unwrap();
            let packed = encoder.finish().unwrap();
            let name_bytes = name.as_bytes();
            bomb.extend_from_slice(b"PK\x03\x04");
            bomb.extend_from_slice(&20u16.to_le_bytes());
            bomb.extend_from_slice(&0u16.to_le_bytes());
            bomb.extend_from_slice(&8u16.to_le_bytes());
            bomb.extend_from_slice(&0u32.to_le_bytes());
            bomb.extend_from_slice(&crc.sum().to_le_bytes());
            bomb.extend_from_slice(&(packed.len() as u32).to_le_bytes());
            bomb.extend_from_slice(&(raw.len() as u32).to_le_bytes());
            bomb.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            bomb.extend_from_slice(&0u16.to_le_bytes());
            bomb.extend_from_slice(name_bytes);
            bomb.extend_from_slice(&packed);

            central.extend_from_slice(b"PK\x01\x02");
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&8u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&crc.sum().to_le_bytes());
            central.extend_from_slice(&(packed.len() as u32).to_le_bytes());
            central.extend_from_slice(&(raw.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name_bytes);
        }
        let cd_offset = bomb.len() as u32;
        let cd_size = central.len() as u32;
        bomb.extend_from_slice(&central);
        bomb.extend_from_slice(b"PK\x05\x06");
        bomb.extend_from_slice(&0u32.to_le_bytes());
        bomb.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        bomb.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        bomb.extend_from_slice(&cd_size.to_le_bytes());
        bomb.extend_from_slice(&cd_offset.to_le_bytes());
        bomb.extend_from_slice(&0u16.to_le_bytes());

        assert!(bomb.len() < 64 << 10);
        let reply = call(
            &mut worker,
            json!({"op":"open","name":"bomb.3mf","limits":{"expanded_bytes": 131_072}}),
            &bomb,
        );
        assert_eq!(reply["report"]["code"], "limit_exceeded", "{reply}");
    }
}
