//! One decoded file per worker, with versioned JSON messages and separate binary buffers

use feruscad_exchange::{
    Exchange, ExchangeError, FileUnit, Inputs, Limits, Policy, Refusal, Report, Selection, Session,
    SvgLook, Target, supported_formats,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

mod experimental;
#[cfg(feature = "experimental")]
mod adapters {
    #[cfg(feature = "experimental-parasolid")]
    pub(crate) mod parasolid;
}

const MAX_INPUT: usize = 25 * 1024 * 1024;
const MAX_TRIANGLES: usize = 500_000;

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

#[derive(Deserialize)]
#[serde(tag = "format", rename_all = "lowercase", deny_unknown_fields)]
enum Output {
    #[serde(rename = "3mf")]
    Threemf,
    Obj,
    Glb,
    Stl,
    Dxf,
    Svg {
        #[serde(default)]
        look: Look,
    },
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Look {
    #[default]
    Cut,
    Picture,
}

/// Either output is open to every file, and the session says which ones it can make
#[cfg(feature = "experimental")]
#[derive(Deserialize)]
#[serde(untagged, expecting = "unknown target")]
enum Wanted {
    Standard(Output),
    Experimental(experimental::Target),
}

#[cfg(not(feature = "experimental"))]
type Wanted = Output;

impl From<Output> for Target {
    fn from(output: Output) -> Self {
        match output {
            Output::Threemf => Self::Threemf,
            Output::Obj => Self::Obj,
            Output::Glb => Self::Glb,
            Output::Stl => Self::StlBinary,
            Output::Dxf => Self::Dxf,
            Output::Svg { look: Look::Cut } => Self::Svg(SvgLook::Cut),
            Output::Svg {
                look: Look::Picture,
            } => Self::Svg(SvgLook::Picture),
        }
    }
}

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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Job {
    handle: u32,
    selection: Scope,
    target: Wanted,
    #[serde(default)]
    allow_repairs: bool,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Bounds {
    input_bytes: Option<usize>,
    triangles: Option<usize>,
}

impl Bounds {
    fn limits(self) -> Limits {
        let mut limits = Limits {
            input_bytes: self.input_bytes.unwrap_or(MAX_INPUT).min(MAX_INPUT),
            triangles: self.triangles.unwrap_or(MAX_TRIANGLES).min(MAX_TRIANGLES),
            ..Limits::default()
        };
        limits.budget.triangles = Some(MAX_TRIANGLES);
        limits
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Init,
    Open {
        name: String,
        unit: Option<Unit>,
        #[serde(default)]
        limits: Bounds,
        #[serde(default)]
        experimental: bool,
    },
    Plan(Job),
    Convert(Job),
    Close {
        handle: u32,
    },
}

#[derive(Default)]
struct Reply {
    json: Vec<u8>,
    artifact: Vec<u8>,
    preview: Vec<u8>,
}

impl Reply {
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

#[derive(Default)]
struct Worker {
    generation: u32,
    session: Option<Session>,
    experimental: experimental::Experimental,
}

impl Worker {
    fn dispatch(&mut self, request: &[u8], input: &[u8]) -> Reply {
        let request = match serde_json::from_slice(request) {
            Ok(request) => request,
            Err(error) => return Reply::data(json!({"error":error.to_string()})),
        };
        match request {
            Request::Init => Reply::data(json!({
                "formats": supported_formats(), "input_bytes": MAX_INPUT, "triangles": MAX_TRIANGLES,
                "experimental_formats": experimental::formats()
            })),
            Request::Open {
                name,
                unit,
                limits,
                experimental,
            } => {
                self.session = None;
                self.experimental.close();
                let limits = limits.limits();
                match self.experimental.open(&name, input, experimental, &limits) {
                    Some(Ok(inventory)) => {
                        self.generation += 1;
                        return Reply::data(
                            json!({"handle":self.generation,"inventory":inventory}),
                        );
                    }
                    Some(Err(reply)) => return reply,
                    None => {}
                }
                let mut inputs = Inputs::new(&name, input);
                inputs.unit = unit.map(FileUnit::from);
                match Exchange::open(inputs, limits.clone()) {
                    Ok(session) => {
                        self.generation += 1;
                        if experimental {
                            self.experimental.keep(&session, input, &limits);
                        }
                        let reply = Reply::data(
                            json!({"handle":self.generation,"inventory":session.inspect()}),
                        );
                        self.session = Some(session);
                        reply
                    }
                    Err(error) => Reply::refused(None, None, error),
                }
            }
            Request::Plan(job) => self.run(job, false),
            Request::Convert(job) => self.run(job, true),
            Request::Close { handle } => {
                let is_open = handle == self.generation
                    && (self.session.take().is_some() | self.experimental.close());
                if !is_open {
                    return Reply::refused(None, None, Refusal::WrongSession.into());
                }
                Reply::data(json!({"closed":handle}))
            }
        }
    }

    fn run(&mut self, job: Job, execute: bool) -> Reply {
        let selection = match job.selection {
            Scope::Whole => Selection::Whole,
            Scope::Subset(ids) => Selection::Subset(ids),
        };
        let policy = if job.allow_repairs {
            Policy::AllowRepairs
        } else {
            Policy::Standard
        };
        #[cfg(feature = "experimental")]
        let job_target = match job.target {
            Wanted::Standard(output) if self.session.is_some() || !self.experimental.is_open() => {
                output
            }
            wanted => {
                let order = experimental::Order {
                    selection,
                    target: match wanted {
                        Wanted::Standard(output) => experimental::Target::Standard(output.into()),
                        Wanted::Experimental(target) => target,
                    },
                    policy,
                    execute,
                };
                if job.handle != self.generation {
                    let refusal = Refusal::WrongSession;
                    return experimental::refused(json!(null), Some(&order), &refusal);
                }
                return self.experimental.run(self.session.as_ref(), &order);
            }
        };
        #[cfg(not(feature = "experimental"))]
        let job_target = job.target;
        let target = job_target.into();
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
                let mut reply = match preview(target, &artifact) {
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
fn preview(output: Target, bytes: &[u8]) -> Result<Option<(Target, Vec<u8>)>, ExchangeError> {
    let (file, unit, target) = match output {
        Target::Dxf => ("preview.dxf", None, Target::Svg(SvgLook::Picture)),
        Target::Threemf => ("preview.3mf", None, Target::Glb),
        Target::Obj => ("preview.obj", Some(FileUnit::Millimeter), Target::StlBinary),
        Target::Glb | Target::StlBinary | Target::Svg(_) => return Ok(None),
    };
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
#[allow(unsafe_code)]
mod abi {
    use super::{Reply, Worker};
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
            let (request, input) = bytes.split_at(json_size);
            state.reply = state.worker.dispatch(request, input);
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn call(worker: &mut Worker, request: Value, input: &[u8]) -> Value {
        let reply = worker.dispatch(&serde_json::to_vec(&request).unwrap(), input);
        assert!(reply.artifact.is_empty());
        serde_json::from_slice(&reply.json).unwrap()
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
    fn callers_can_only_lower_the_browser_limits() {
        let limits = Bounds {
            input_bytes: Some(usize::MAX),
            triangles: Some(usize::MAX),
        }
        .limits();
        assert_eq!(
            (limits.input_bytes, limits.triangles),
            (26_214_400, 500_000)
        );
        let mut worker = Worker::default();
        let request = json!({"op":"open","name":"test","limits":{"input_bytes":2}});
        assert_eq!(
            call(&mut worker, request, b"abc")["report"]["code"],
            "limit_exceeded"
        );
    }
}
