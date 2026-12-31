//! What the parts around a screw answer

use feruscad_files::parametric::{SCREW_ASKS, SCREW_WAYS, ScrewFinding, ScrewLook, ScrewMeasure};
use feruscad_kernel as kernel;

use super::FastenerInstall;
use crate::fault::{Fault, FaultCode, Result};
use crate::name::Name;
use crate::part::Part;
use crate::place::Plane;
use crate::report::{Answer, AnswerKey, Basis, Detail, HardwareAsk, Limits, Subject, Verdict};

/// The answers of a screw to all questions about it
pub(super) fn answers(install: &FastenerInstall, parts: &[Part]) -> Vec<Answer> {
    let in_time = kernel::check_budget().map_err(|e| Fault::of_shape("check of a screw", e));
    let frame = in_time.and_then(|()| Plane::facing(install.at, -install.into));
    let looked = frame.and_then(|frame| Ok((frame.0, look(install, parts, frame.0)?)));
    let (frame, look) = match looked {
        Ok(own) => own,
        Err(fault) => return unknown(install, &fault),
    };
    let found = SCREW_ASKS
        .into_iter()
        .filter_map(|ask| match look.found(ask) {
            Ok(found) => Some(answer(install, &frame, ask, found?)),
            Err(own) => {
                let fault = Fault::new(FaultCode::Unclear, own.about, own.why);
                Some(unclear(install, ask, &fault))
            }
        });
    found.collect()
}

fn look<'a>(
    install: &'a FastenerInstall,
    parts: &'a [Part],
    frame: kernel::Plane,
) -> Result<ScrewLook<'a>> {
    let faulty = |why: String| Fault::new(FaultCode::BadOptions, install.fastener.to_string(), why);
    let own = |part: &'a Part| Ok((part.name().as_str(), part.placed_whole()?));
    let named = |name: &'a Name| {
        let part = parts.iter().find(|part| part.name() == name);
        own(part.ok_or_else(|| {
            let reason = "the screw needs this part";
            Fault::new(FaultCode::UnknownPart, name.as_str(), reason)
        })?)
    };
    let stack = install.stack.iter().map(named).collect::<Result<_>>()?;
    let others = parts.iter().filter(|part| {
        let mut names = install.names();
        names.all(|name| name != part.name())
    });
    let around = others.map(own).collect::<Result<_>>()?;
    let screw = install.sized().map_err(faulty)?;
    ScrewLook::new(screw, frame, stack, around).map_err(faulty)
}

impl FastenerInstall {
    pub(crate) fn keys(&self) -> Vec<AnswerKey> {
        SCREW_ASKS.map(|ask| key(self, ask)).into()
    }
}

fn named(install: &FastenerInstall, ask: Option<HardwareAsk>) -> Answer {
    let key = key(install, ask);
    let answer = Answer::new(key.subject, Verdict::NotClear, String::new());
    key.apply(answer)
}

fn key(install: &FastenerInstall, ask: Option<HardwareAsk>) -> AnswerKey {
    let (subject, parts) = match ask {
        Some(_) => (Subject::Fastener, install.stack.clone()),
        None => (Subject::ToolAccess, vec![install.stack[0].clone()]),
    };
    AnswerKey {
        subject,
        parts,
        detail: Some(Detail::Placed {
            at: install.at,
            way: install.into,
            ask,
        }),
    }
}

fn answer(
    install: &FastenerInstall,
    frame: &kernel::Plane,
    ask: Option<HardwareAsk>,
    found: ScrewFinding,
) -> Answer {
    let place = kernel::Affine::onto(*frame).point(found.at);
    let assumption = match ask {
        Some(HardwareAsk::Wall | HardwareAsk::Floor) => {
            format!("measured along {SCREW_WAYS} ways around the axis, so a gap between them is not seen")
        }
        Some(_) => "the screw is as large as its standard allows, and sits where the design says".into(),
        None => "the tool goes straight to the head. Nothing is said about its handle, or about how the screw itself gets there".into(),
    };
    let (measured, limits) = match found.measure {
        None => (None, None),
        Some(ScrewMeasure::AtLeast { found, limit }) => {
            (Some(found.into()), Some(Limits::AtLeast(limit.into())))
        }
        Some(ScrewMeasure::AtMost { found, limit }) => {
            (Some(found.into()), Some(Limits::AtMost(limit.into())))
        }
    };
    Answer {
        verdict: if found.is_right {
            Verdict::Holds(Basis::Sampled)
        } else {
            Verdict::Fails(Basis::Sampled)
        },
        measured,
        limits,
        place: Some(place.into()),
        text: format!("{}. The screw is {}", found.text, install.fastener),
        assumptions: vec![assumption],
        ..named(install, ask)
    }
}

fn unclear(install: &FastenerInstall, ask: Option<HardwareAsk>, fault: &Fault) -> Answer {
    Answer {
        text: fault.to_string(),
        ..named(install, ask)
    }
}

/// The answers when nothing can be measured
fn unknown(install: &FastenerInstall, fault: &Fault) -> Vec<Answer> {
    let asks = [HardwareAsk::Head, HardwareAsk::Thread, HardwareAsk::Wall];
    let asks = asks.into_iter().map(Some).chain([None]);
    asks.map(|ask| unclear(install, ask, fault)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Direction, Fastener, FastenerKind, Medium, MetricSize, Point3, Solid, mm};

    #[test]
    fn a_missing_middle_part_leaves_the_whole_stack_unresolved() {
        let solid = Solid::block(mm(10.0), mm(10.0), mm(10.0), Point3::ORIGIN).unwrap();
        let part = |name| Part::new(name, &solid).unwrap();
        let parts = [part("lid"), part("base")];
        let screw = Fastener::new(FastenerKind::SocketHeadCap, MetricSize::M3, mm(16.0)).unwrap();
        let install = FastenerInstall::new(
            screw,
            Point3::ORIGIN,
            -Direction::Z,
            &parts[0],
            &parts[1],
            Medium::Plastic,
        )
        .unwrap()
        .through(&[&part("spacer")])
        .unwrap();
        let found = answers(&install, &parts);
        assert_eq!(found.len(), 4);
        for answer in found {
            assert_eq!(answer.verdict, Verdict::NotClear);
            assert!(answer.text.contains("spacer"));
            assert_eq!((answer.measured, answer.limits), (None, None));
        }
    }
}
