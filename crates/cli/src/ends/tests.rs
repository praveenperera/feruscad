use std::cell::RefCell;
use std::sync::LazyLock;
use std::time::Duration;

use feruscad::{
    Answer, Area, Design, Exceptions, Input, InputValue, Part, Point3, Printer, Quantity, Solid,
    Subject, mm,
};
use feruscad_lang::diagnostic::{Code, Diagnostic};
use feruscad_lang::source::Span;
use feruscad_lang::{InputInfo, InputRule, InputRuleViolation};

use super::probes::{Share, Shares};
use super::{EndBuild, Ends, Moved, Outcome, try_ends, try_ends_with};
use crate::show::WarningCounts;

/// A whole number from 1 to 3 that stands at 2
fn number(name: &str) -> InputInfo {
    InputInfo {
        name: name.into(),
        doc: String::new(),
        ty: "Int".into(),
        default: "2".into(),
        range: Some(("1".into(), "3".into())),
        choices: Vec::new(),
        edges: vec!["1".into(), "3".into()],
    }
}

/// A switch that is on
fn switch(name: &str) -> InputInfo {
    InputInfo {
        ty: "Bool".into(),
        default: "true".into(),
        range: None,
        edges: vec!["false".into(), "true".into()],
        ..number(name)
    }
}

fn refused(why: &str) -> Outcome {
    let why = Diagnostic::new(Code::Refused, Span::default(), why);
    Outcome::ModelRefuses(Box::new(why))
}

fn fails() -> Outcome {
    Outcome::Fails {
        has_finding: true,
        why: "fails bodies:post: it is in 2 pieces".into(),
    }
}

/// A rule that reads these inputs and does not hold
fn ruled_out(text: &str, inputs: &[&str]) -> Outcome {
    let rule = InputRule {
        text: text.into(),
        reason: None,
        inputs: inputs.iter().map(|own| own.to_string()).collect(),
        span: Span::default(),
    };
    let values = Vec::new();
    Outcome::RuledOut(vec![InputRuleViolation { rule, values }])
}

fn stand_of(own: &InputInfo) -> Input {
    let value = match own.ty.as_str() {
        "Bool" => InputValue::Switch(own.default == "true"),
        "Int" => InputValue::Count(own.default.parse().expect("int default")),
        _ => InputValue::Quantity(Quantity::parse(&own.default).expect("quantity default")),
    };
    Input::new(own.name.clone(), value)
}

/// Tries a model that is a rule about its sizes, and gives the builds that it took
fn tried(
    inputs: &[InputInfo],
    most: usize,
    rule: impl Fn(&dyn Fn(&str) -> i32) -> Outcome,
) -> (Ends, Vec<Moved>) {
    let stands: Vec<Input> = inputs.iter().map(stand_of).collect();
    let stand_strings: Vec<(String, String)> = inputs
        .iter()
        .map(|own| (own.name.clone(), own.default.clone()))
        .collect();
    let builds = RefCell::new(Vec::new());
    let mut build = |moved: Moved| {
        builds.borrow_mut().push(moved.clone());
        let value = |name: &str| {
            let mut all = moved.iter().chain(&stand_strings);
            let (_, value) = all.find(|(own, _)| own == name).expect("a size");
            value.parse().unwrap_or(i32::from(value == "true"))
        };
        EndBuild {
            outcome: rule(&value),
            warnings: Some(Vec::new()),
            trouble: "nothing to stand on\n".into(),
            json: Vec::new(),
            took: Duration::ZERO,
            moved,
        }
    };
    let ends = try_ends(inputs, &stands, Vec::new(), most, &mut build);
    (ends, builds.into_inner())
}

fn text(ends: &Ends) -> String {
    let mut out = String::new();
    ends.text(&mut out);
    out
}

/// The lines about combinations, so with two sizes at least
fn sets(ends: &Ends) -> Vec<String> {
    let text = text(ends);
    let lines = text.lines().filter(|line| line.matches('=').count() > 1);
    lines.map(String::from).collect()
}

/// Five sizes that are good alone, a rod that is only good with a short throw, and what goes wrong with two or three of them
fn clashing(size: &dyn Fn(&str) -> i32) -> Outcome {
    if size("rod") == 1 && size("throw") > 1 {
        refused("the rod is too short for the throw")
    } else if size("wall") == 3 && size("slot") == 1 {
        refused("there is no room for the slot")
    } else if ["rib", "wall", "slot"].iter().all(|own| size(own) == 3) {
        fails()
    } else {
        Outcome::Holds
    }
}

fn clashing_inputs() -> Vec<InputInfo> {
    let mut all: Vec<InputInfo> = ["wall", "slot", "rib", "throw", "rod"].map(number).into();
    all.insert(3, switch("lid"));
    all
}

#[test]
fn sizes_are_tried_together_and_only_those_that_it_takes_are_named() {
    let (ends, builds) = tried(&clashing_inputs(), 40, clashing);
    let text = text(&ends);
    assert!(!ends.is_good());
    // an end where a size stands already is not built again
    let alone = builds.iter().filter(|own| own.len() == 1).count();
    assert_eq!(alone, 11);
    for line in [
        "\nthe model refuses it with rod=1: the rod is too short for the throw\n",
        "\n11 ends: 10 hold, the model refuses 1, which is no failure\n",
    ] {
        assert!(text.contains(line), "{text}");
    }
    // all low holds with the short rod, and all high needs only three of its five to fail
    assert_eq!(
        sets(&ends)[..2],
        [
            "holds with wall=1 slot=1 rib=1 throw=1 rod=1",
            "fails with wall=3 slot=3 rib=3"
        ]
    );
    assert_eq!(sets(&ends).len(), 3, "{text}");
    assert_eq!(
        sets(&ends)[2],
        "the model refuses it with wall=3 slot=1: there is no room for the slot"
    );
    // five numbers with two ends and a switch with one
    let together = builds.len() - alone;
    assert!(
        text.contains(&format!(
            "together: all 50 pairs of ends, in builds of {together} of 474 combinations\n"
        )),
        "{text}"
    );
    assert_eq!(ends.failures(), "1 combination of ends failed");
}

#[test]
fn no_more_is_built_than_allowed_and_the_rest_is_never_called_tried() {
    for most in [0, 1, 3, 7, 40] {
        let (ends, builds) = tried(&clashing_inputs(), most, clashing);
        let together = builds.iter().filter(|own| own.len() > 1).count();
        assert_eq!(ends.together.builds, together);
        assert!(together <= most, "{together} of {most}");
        // each build is another one
        for (at, own) in builds.iter().enumerate() {
            assert!(!builds[..at].contains(own), "{own:?} twice");
        }
        let text = text(&ends);
        assert_eq!(text.contains("all 50 pairs"), most == 40, "{text}");
        assert!(!text.contains("of all"), "{text}");
        if most == 0 {
            assert!(text.contains("only one size moved at a time. --builds 40 also"));
        } else if most < 40 {
            let more = format!(". --builds {} tries more\n", 2 * most);
            assert!(text.contains(&more), "{text}");
            assert!(
                text.contains(" of 50 pairs of ends, in builds of "),
                "{text}"
            );
        }
    }
}

#[test]
fn every_combination_is_only_all_when_all_were_built() {
    let two = [number("a"), number("b")];
    let (ends, builds) = tried(&two, 40, |_| Outcome::Holds);
    assert_eq!(builds.len(), 8);
    let whole = text(&ends);
    assert!(whole.contains(
        "together: all 4 pairs of ends, in builds of all 4 combinations\nvalues between the ends can still go wrong\n"
    ), "{whole}");
    let (ends, builds) = tried(&two, 3, |_| Outcome::Holds);
    assert_eq!(builds.len(), 7);
    assert!(
        text(&ends).contains("together: 3 of 4 pairs of ends, in builds of 3 of 4 combinations")
    );

    // three share their builds, so all pairs were there and most combinations were not
    let three = [number("a"), number("b"), number("c")];
    let (ends, builds) = tried(&three, 40, |_| Outcome::Holds);
    let together = builds.len() - 6;
    assert!(together < 12, "{together}");
    let part = format!(
        "all 12 pairs of ends, in builds of {together} of 20 combinations\nthe other combinations, and"
    );
    assert!(text(&ends).contains(&part), "{}", text(&ends));

    // one size alone has nothing to stand with
    let (ends, _) = tried(&two[..1], 40, |_| Outcome::Holds);
    assert_eq!(
        text(&ends),
        "holds with a=1\nholds with a=3\n2 ends: 2 hold\nrange ends [evidence: sampled]\n"
    );
}

/// Refuses the lowest three together, while two of them already give no shape
#[test]
fn no_failure_hides_behind_a_refusal() {
    let rule = |size: &dyn Fn(&str) -> i32| match ["a", "b", "c"].map(size) {
        [1, 1, 1] => refused("too small together"),
        [1, 1, _] => fails(),
        _ => Outcome::Holds,
    };
    // in the first of these no build is left after the first reduction
    for most in [4, 40] {
        let (ends, _) = tried(&["a", "b", "c"].map(number), most, rule);
        assert!(!ends.is_good());
        let sets = sets(&ends);
        assert!(sets.contains(&"fails with a=1 b=1".into()), "{sets:?}");
        let refusal = "the model refuses it with a=1 b=1 c=1: too small together";
        assert!(sets.contains(&refusal.into()), "{sets:?}");
    }
}

/// Refuses one end alone, and beside another end for a reason of its own or for the same one with other numbers
#[test]
fn a_pair_that_is_refused_for_a_new_reason_is_told() {
    let rule = |size: &dyn Fn(&str) -> i32| match ["a", "b", "c"].map(size) {
        [1, 3, _] => refused("the slot is wider than the wall"),
        [1, 2, c] => refused(&format!("it needs {} mm", 10 * c)),
        _ => Outcome::Holds,
    };
    let (ends, _) = tried(&["a", "b", "c"].map(number), 40, rule);
    assert!(ends.is_good());
    let text = text(&ends);
    assert!(text.contains("the model refuses it with a=1: it needs 20 mm\n"));
    assert!(text.contains("the model refuses it with a=1 b=3: the slot is wider than the wall\n"));
    // the same reason with 10 and 30 mm is no news
    assert!(!text.contains("a=1 c="), "{text}");
    assert!(text.contains("together: all 12 pairs"), "{text}");
}

#[test]
fn what_fails_alone_is_a_failure_and_stays_out_of_the_pairs() {
    let rule = |size: &dyn Fn(&str) -> i32| match size("a") {
        3 => fails(),
        _ => Outcome::Holds,
    };
    let (ends, builds) = tried(&["a", "b"].map(number), 40, rule);
    assert!(!ends.is_good());
    assert_eq!(ends.failures(), "1 of 4 ends failed");
    assert!(text(&ends).contains("\nfails with a=3\nnothing to stand on\n"));
    let with_it = |own: &&Moved| own.len() > 1 && own.contains(&("a".into(), "3".into()));
    assert_eq!(builds.iter().filter(with_it).count(), 0);
}

/// Any rule about sizes ends, with honest numbers and no failure that a build had and nobody hears of
#[test]
fn every_failure_that_was_built_is_told() {
    let inputs: Vec<InputInfo> = ["a", "b", "c", "d", "e"].map(number).into();
    for seed in 0..400_u64 {
        let failures = RefCell::new(0);
        let rule = |size: &dyn Fn(&str) -> i32| {
            let place = inputs
                .iter()
                .fold(seed, |at, own| at * 3 + size(&own.name) as u64 - 1);
            // spreads the places without a pattern
            let mixed = (place ^ (place >> 7)).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 58;
            match mixed {
                0..4 => {
                    *failures.borrow_mut() += 1;
                    fails()
                }
                4..10 => refused("they do not go together"),
                _ => Outcome::Holds,
            }
        };
        for most in [5, 40, 1000] {
            *failures.borrow_mut() = 0;
            let (ends, builds) = tried(&inputs, most, rule);
            let has_failed = *failures.borrow() > 0;
            assert_eq!(ends.is_good(), !has_failed, "seed {seed}: {}", text(&ends));
            let together = builds.iter().filter(|own| own.len() > 1).count();
            assert_eq!(ends.together.builds, together);
            assert!(together <= most);
        }
    }
}

/// Two of five sizes do not go together, so whatever the others are
#[test]
fn what_a_rule_does_not_allow_is_no_build_and_its_ends_are_named() {
    let rule = |size: &dyn Fn(&str) -> i32| match ["b", "d"].map(size) {
        [3, 1] => ruled_out("d > b - 2", &["d", "b"]),
        _ => Outcome::Holds,
    };
    let inputs = ["a", "b", "c", "d", "e"].map(number);
    let (ends, rows) = tried(&inputs, 40, rule);
    assert!(ends.is_good());
    let text = text(&ends);
    let line = "\nruled out by input rule with b=3 d=1: require d > b - 2\n";
    assert_eq!(text.matches("ruled out by input rule with").count(), 1);
    assert!(text.contains(line), "{text}");
    let own = &ends.together;
    assert_eq!(
        (own.pairs, own.pairs_tried, own.pairs_ruled_out),
        (40, 39, 1)
    );
    let together = rows.iter().filter(|own| own.len() > 1).count();
    assert_eq!(own.builds + own.ruled_out, together);
    assert!(text.contains("together: all 39 other pairs of ends, in builds of "));
}

#[test]
fn an_end_that_a_rule_does_not_allow_alone_is_tried_beside_others() {
    let rule = |size: &dyn Fn(&str) -> i32| match ["a", "b"].map(size) {
        [1, 1] => fails(),
        [1, 2 | 3] => ruled_out("a >= b", &["a", "b"]),
        _ => Outcome::Holds,
    };
    let (ends, _) = tried(&["a", "b"].map(number), 40, rule);
    assert!(!ends.is_good());
    let text = text(&ends);
    for line in [
        "ruled out by input rule with a=1: require a >= b\n",
        "\n4 ends: 3 hold, 1 is ruled out by input rules and not built\n",
        "\nfails with a=1 b=1\n",
        "\nruled out by input rules and not built: 1 pair and 1 combination of ends\n",
        "\ntogether: all 3 other pairs of ends, in builds of 3 of 4 combinations\nvalues between",
    ] {
        assert!(text.contains(line), "{text}");
    }
}

#[test]
fn ends_that_no_rule_allows_are_never_called_good() {
    let rule = |size: &dyn Fn(&str) -> i32| match ["a", "b"].map(size) {
        [2, 2] => Outcome::Holds,
        _ => ruled_out("a == 2 && b == 2", &["a", "b"]),
    };
    for most in [0, 1, 40] {
        for inputs in [&["a", "b"].map(number)[..], &[number("a"), switch("b")]] {
            let (ends, _) = tried(inputs, most, rule);
            assert!(!ends.is_good(), "{}", text(&ends));
            assert_eq!(
                ends.failures(),
                "every end is ruled out by input rules, so none was built"
            );
            assert!(text(&ends).contains("nothing was built at the ends, so nothing is known"));
            assert_eq!(ends.together.builds, 0);
        }
    }
    // without any end there was nothing to rule out
    assert!(tried(&[], 40, rule).0.is_good());
}

/// Builds and rows without one are counted apart for any rules, and a rule keeps no failure from being told
#[test]
fn rules_and_builds_are_counted_apart() {
    let inputs: Vec<InputInfo> = ["a", "b", "c", "d", "e"].map(number).into();
    for seed in 0..200_u64 {
        let (failures, allowed) = (RefCell::new(0), RefCell::new(0));
        let mixed = |place: u64| (place ^ (place >> 7)).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 58;
        let rule = |size: &dyn Fn(&str) -> i32| {
            let place = |names: &[&str], start: u64| {
                let all = names.iter();
                all.fold(start, |at, own| at * 3 + size(own) as u64 - 1)
            };
            let as_given = |names: &[&str]| names.iter().all(|own| size(own) == 2);
            for names in [&["a", "b"][..], &["b", "c", "d"]] {
                if !as_given(names) && mixed(place(names, seed + 1000)) < 16 {
                    return ruled_out("they go together", names);
                }
            }
            if inputs.iter().filter(|own| size(&own.name) != 2).count() > 1 {
                *allowed.borrow_mut() += 1;
            }
            if mixed(place(&["a", "b", "c", "d", "e"], seed)) < 4 {
                *failures.borrow_mut() += 1;
                return fails();
            }
            Outcome::Holds
        };
        for most in [5, 40, 1000] {
            (*failures.borrow_mut(), *allowed.borrow_mut()) = (0, 0);
            let (ends, rows) = tried(&inputs, most, rule);
            assert_eq!(ends.is_good(), *failures.borrow() == 0, "{}", text(&ends));
            let own = &ends.together;
            assert_eq!(own.builds, *allowed.borrow(), "seed {seed}");
            let together = rows.iter().filter(|own| own.len() > 1).count();
            assert_eq!(own.builds + own.ruled_out, together);
            assert!(own.builds <= most);
            assert!(own.pairs_tried + own.pairs_ruled_out <= own.pairs);
        }
    }
}

fn length(name: &str, default: &str, low: &str, high: &str) -> InputInfo {
    InputInfo {
        name: name.into(),
        doc: String::new(),
        ty: "Length".into(),
        default: default.into(),
        range: Some((low.into(), high.into())),
        choices: Vec::new(),
        edges: vec![low.into(), high.into()],
    }
}

fn overhang_warning(area_mm2: f64, width_mm: f64) -> Answer {
    static TEMPLATE: LazyLock<Answer> = LazyLock::new(|| {
        let post =
            Solid::block(mm(20.0), mm(20.0), mm(20.0), (mm(0.0), mm(0.0), mm(10.0))).expect("post");
        let shelf = Solid::block(mm(10.0), mm(6.0), mm(4.0), (mm(0.0), mm(-12.0), mm(15.0)))
            .expect("shelf");
        let joined = post.join(&shelf).expect("join");
        let part = Part::new("post", &joined).expect("part");
        let verified = Design::new(&Printer::unmeasured(), vec![part], Vec::new(), Vec::new())
            .expect("design")
            .verify(&Exceptions::none())
            .expect("verify");
        verified
            .report()
            .answers
            .iter()
            .find(|own| own.subject == Subject::Overhang && own.is_warning)
            .expect("overhang warning")
            .clone()
    });
    let mut own = TEMPLATE.clone();
    own.measured = Some(Area::mm2(area_mm2).into());
    own.place = Some(Point3::new(mm(width_mm / 2.0), mm(-15.0), mm(13.0)));
    own.text = format!(
        "warning: faces down within 40 degrees of level, and {area_mm2} mm2 of it may need supports. Those faces lie inside {width_mm} x 5 x 0 mm"
    );
    own
}

fn json_value(ends: &Ends) -> serde_json::Value {
    let counts = WarningCounts {
        as_given: 0,
        at_ends: ends.new_warnings(),
        inside: ends.warnings_inside(),
    };
    serde_json::from_str(&ends.json(counts).to_string()).expect("valid JSON")
}

/// A length, a count or a switch by its name, a switch as 0 or 1
type Sizes<'a> = &'a dyn Fn(&str) -> f64;

/// How much a model may build, and how long each build takes
#[derive(Clone, Copy)]
struct Tries {
    most: usize,
    shares: Shares,
    took: Duration,
}

impl Default for Tries {
    fn default() -> Self {
        Self {
            most: 40,
            shares: Shares::default(),
            took: Duration::ZERO,
        }
    }
}

/// Runs a model that is clean as given and says by its sizes what came of it and how much hangs over how wide a ledge. Gives all its
/// builds too
fn ledge(
    inputs: &[InputInfo],
    tries: Tries,
    rule: impl Fn(Sizes<'_>) -> (Outcome, Option<(f64, f64)>),
) -> (Ends, Vec<Moved>) {
    warned_ends(inputs, tries, Vec::new(), |size| {
        let (outcome, hangs) = rule(size);
        let warned = hangs.map(|(area, width)| overhang_warning(area, width));
        (outcome, warned.into_iter().collect())
    })
}

/// The same for a model with any warnings, which has these as given
fn warned_ends(
    inputs: &[InputInfo],
    tries: Tries,
    as_given: Vec<Answer>,
    rule: impl Fn(Sizes<'_>) -> (Outcome, Vec<Answer>),
) -> (Ends, Vec<Moved>) {
    let stands: Vec<Input> = inputs.iter().map(stand_of).collect();
    let builds = RefCell::new(Vec::new());
    let mut build = |moved: Moved| {
        builds.borrow_mut().push(moved.clone());
        let size = |name: &str| {
            let own = moved.iter().find(|(own, _)| own == name);
            let default = || {
                &inputs
                    .iter()
                    .find(|own| own.name == name)
                    .expect("input")
                    .default
            };
            match own.map_or_else(default, |(_, value)| value).as_str() {
                "true" => 1.0,
                "false" => 0.0,
                text => Quantity::parse(text).expect("a size").in_usual_unit().0,
            }
        };
        let (outcome, warned) = rule(&size);
        let is_judged = matches!(outcome, Outcome::Holds | Outcome::Fails { .. });
        EndBuild {
            outcome,
            warnings: is_judged.then_some(warned),
            trouble: String::new(),
            json: Vec::new(),
            took: tries.took,
            moved,
        }
    };
    let Tries { most, shares, .. } = tries;
    let ends = try_ends_with(inputs, &stands, as_given, most, shares, &mut build);
    (ends, builds.into_inner())
}

fn without_builds(own: Share) -> Share {
    Share { builds: 0, ..own }
}

/// What hangs over, if the ledge is as long as this at least
fn beyond(start: f64, reach: f64, width: f64) -> Option<(f64, f64)> {
    (reach > start).then_some((reach * width, width))
}

#[test]
fn the_place_where_a_warning_begins_has_only_sizes_that_were_built() {
    for (default, high, start) in [
        ("1mm", "6mm", 4.0),
        ("1mm", "6mm", 1.2),
        ("1.2376mm", "1.2392mm", 1.2379),
        ("0.00003mm", "900mm", 0.01),
    ] {
        let inputs = [length("reach", default, default, high)];
        let rule = |size: Sizes<'_>| (Outcome::Holds, beyond(start, size("reach"), 10.0));
        let (ends, builds) = ledge(&inputs, Tries::default(), rule);
        // the one end that is not as given, and six more
        assert_eq!(builds.len(), 7, "{builds:?}");
        let onset = &json_value(&ends)["warnings"][0]["onset"];
        let (clean, warns) = (&onset["clean"], &onset["warns"]);
        let built = |own: &serde_json::Value| {
            let is_it = |moved: &Moved| *own == moved[0].1;
            *own == default || builds.iter().any(is_it)
        };
        assert!(built(clean) && built(warns), "{onset} of {builds:?}");
        let value = |own: &serde_json::Value| {
            let text = own.as_str().expect("a size");
            Quantity::parse(text).expect("a size").in_usual_unit().0
        };
        assert!(value(clean) <= start && start < value(warns), "{onset}");
        assert_eq!(onset["steps"], 6);
        let (clean, warns) = (clean.as_str().expect("size"), warns.as_str().expect("size"));
        let line =
            format!("first with reach={high} (starts around reach={warns}, clean at {clean}):");
        assert!(text(&ends).contains(&line), "{}", text(&ends));
    }
}

#[test]
fn no_place_is_told_without_builds_or_time_for_it() {
    let inputs = [length("reach", "1mm", "1mm", "6mm")];
    let rule = |size: Sizes<'_>| (Outcome::Holds, beyond(4.0, size("reach"), 10.0));
    let shares = Shares::default();
    let no_time = Share {
        time: Duration::ZERO,
        ..shares.place
    };
    for place in [without_builds(shares.place), no_time] {
        let tries = Tries {
            shares: Shares { place, ..shares },
            ..Tries::default()
        };
        let (ends, builds) = ledge(&inputs, tries, rule);
        assert_eq!(builds.len(), 1);
        assert!(!text(&ends).contains("starts around"), "{}", text(&ends));
        assert!(json_value(&ends)["warnings"][0]["onset"].is_null());
    }
    // one build of these takes longer than all may
    let tries = Tries {
        took: Duration::from_secs(11),
        ..Tries::default()
    };
    let (ends, builds) = ledge(&inputs, tries, rule);
    assert_eq!(builds.len(), 1);
    assert!(json_value(&ends)["warnings"][0]["onset"].is_null());
}

#[test]
fn inputs_without_effect_take_nothing_from_the_search_for_the_place() {
    let needed = [
        length("reach", "1mm", "1mm", "6mm"),
        length("wide", "10mm", "8mm", "20mm"),
    ];
    let idle = ["a", "b", "c", "d"].map(|own| length(own, "2mm", "1mm", "3mm"));
    let rule = |size: Sizes<'_>| {
        let found = beyond(4.0, size("reach"), size("wide"));
        (Outcome::Holds, found)
    };
    let onset = |inputs: &[InputInfo]| {
        let tries = Tries {
            took: Duration::from_secs(2),
            ..Tries::default()
        };
        let (ends, _) = ledge(inputs, tries, rule);
        let warning = json_value(&ends)["warnings"][0].clone();
        assert_eq!(warning["worst"]["sizes"], "reach=6mm wide=20mm");
        assert_eq!(warning["worst_inputs_verified"], true);
        warning["onset"].clone()
    };
    let alone = onset(&needed);
    assert_eq!(alone["steps"], 5);
    assert_eq!(onset(&[&idle[..], &needed].concat()), alone);
}

#[test]
fn whole_numbers_and_switches_have_no_place_between_their_ends() {
    for (input, value) in [(number("count"), 3.0), (switch("flag"), 0.0)] {
        let name = input.name.clone();
        let has_range = input.range.is_some();
        let rule = |size: Sizes<'_>| {
            let found = (size(&name) == value).then_some((20.0, 10.0));
            (Outcome::Holds, found)
        };
        let ends = ledge(&[input], Tries::default(), rule).0;
        let warning = &json_value(&ends)["warnings"][0];
        assert!(warning["onset"].is_null(), "{warning}");
        // a switch has no range that could be narrower
        assert_eq!(warning["hint"].is_string(), has_range);
        assert_eq!(text(&ends).contains("narrow the input range"), has_range);
    }
}

#[test]
fn an_input_that_is_idle_only_without_another_is_left_out() {
    let inputs = [
        length("pad", "0mm", "0mm", "5mm"),
        length("cut", "0mm", "0mm", "5mm"),
        length("reach", "1mm", "1mm", "6mm"),
        length("wide", "10mm", "8mm", "20mm"),
    ];
    let rule = |size: Sizes<'_>| {
        let wide = size("wide") - size("cut") + size("pad").min(size("cut"));
        (Outcome::Holds, beyond(4.0, size("reach"), wide))
    };
    let (ends, builds) = ledge(&inputs, Tries::default(), rule);
    let warning = &json_value(&ends)["warnings"][0];
    assert_eq!(warning["worst"]["sizes"], "reach=6mm wide=20mm");
    assert_eq!(
        warning["worst_inputs"],
        serde_json::json!(["reach", "wide"])
    );
    assert_eq!(warning["worst_inputs_verified"], true);
    let worst = ", worst with reach=6mm wide=20mm: 120mm2 ";
    assert!(text(&ends).contains(worst), "{}", text(&ends));
    // each of the two was left out once while the other stood at its end
    for alone in [("reach", "6mm"), ("wide", "20mm")] {
        assert!(builds.contains(&vec![(alone.0.into(), alone.1.into())]));
    }

    let shares = Shares::default();
    let tries = Tries {
        shares: Shares {
            inputs: without_builds(shares.inputs),
            ..shares
        },
        ..Tries::default()
    };
    let (ends, _) = ledge(&inputs, tries, rule);
    let warning = &json_value(&ends)["warnings"][0];
    assert_eq!(
        warning["worst"]["sizes"],
        "pad=5mm cut=5mm reach=6mm wide=20mm"
    );
    assert_eq!(warning["worst_inputs_verified"], false);
}

#[test]
fn an_input_that_a_rule_keeps_is_named_and_not_called_verified() {
    let inputs = [
        length("left", "2mm", "2mm", "4mm"),
        length("right", "2mm", "2mm", "4mm"),
        length("reach", "1mm", "1mm", "6mm"),
        length("wide", "10mm", "10mm", "20mm"),
    ];
    let rule = |size: Sizes<'_>| {
        if size("left") != size("right") {
            return (ruled_out("left == right", &["left", "right"]), None);
        }
        let found = beyond(4.0, size("reach"), size("wide"));
        (Outcome::Holds, found)
    };
    let (ends, _) = ledge(&inputs, Tries::default(), rule);
    let warning = &json_value(&ends)["warnings"][0];
    assert_eq!(
        warning["worst_inputs"],
        serde_json::json!(["left", "right", "reach", "wide"])
    );
    assert_eq!(warning["worst_inputs_verified"], false);
}

#[test]
fn a_size_that_fails_on_the_way_is_told_and_changes_no_verdict() {
    let inputs = [length("reach", "1mm", "1mm", "6mm")];
    let rule = |size: Sizes<'_>| {
        let reach = size("reach");
        let outcome = if reach > 2.0 && reach < 5.0 {
            fails()
        } else {
            Outcome::Holds
        };
        (outcome, beyond(5.5, reach, 10.0))
    };
    let (ends, _) = ledge(&inputs, Tries::default(), rule);
    assert!(ends.is_good());
    let line = "\nfails inside the ranges with reach=3.5mm: fails bodies:post: it is in 2 pieces\n";
    assert!(text(&ends).contains(line), "{}", text(&ends));
    assert_eq!(ends.fails_inside().as_deref(), Some("reach=3.5mm"));
    let inside = &json_value(&ends)["fails_inside"];
    assert_eq!(inside.as_array().map(Vec::len), Some(1), "{inside}");
    assert_eq!(
        (&inside[0]["sizes"][0]["value"], &inside[0]["result"]),
        (&"3.5mm".into(), &"fails".into())
    );
    assert_eq!(inside[0]["why"], "fails bodies:post: it is in 2 pieces");

    // the same for a build that only asked whether an input is needed
    let inputs = [
        length("a", "1mm", "1mm", "3mm"),
        length("b", "1mm", "1mm", "3mm"),
        length("reach", "1mm", "1mm", "6mm"),
    ];
    let rule = |size: Sizes<'_>| match ["a", "b", "reach"].map(size) {
        [3.0, 3.0, 6.0] => (Outcome::Holds, Some((60.0, 10.0))),
        [3.0, 1.0, 6.0] => (fails(), None),
        _ => (Outcome::Holds, None),
    };
    // all high is the only combination within the builds, so the pair is first seen here
    let tries = Tries {
        most: 1,
        ..Tries::default()
    };
    let (ends, _) = ledge(&inputs, tries, rule);
    assert!(ends.is_good());
    assert_eq!(ends.fails_inside().as_deref(), Some("a=3mm reach=6mm"));
    // a failure says nothing about the warning, so nobody has shown that it needs `b`
    let warning = &json_value(&ends)["warnings"][0];
    assert_eq!(warning["worst"]["sizes"], "a=3mm b=3mm reach=6mm");
    assert_eq!(warning["worst_inputs_verified"], false);
}

#[test]
fn a_narrower_range_is_only_offered_where_it_removes_the_warning() {
    let inputs = [switch("flag"), length("reach", "1mm", "1mm", "6mm")];
    let hint = |rule: &dyn Fn(f64, f64) -> Option<(f64, f64)>| {
        let rule = |size: Sizes<'_>| (Outcome::Holds, rule(size("flag"), size("reach")));
        let (ends, _) = ledge(&inputs, Tries::default(), rule);
        let warning = json_value(&ends)["warnings"][0].clone();
        let is_told = text(&ends).contains("narrow the input range");
        assert_eq!(warning["hint"].is_string(), is_told, "{warning}");
        (warning["worst"]["sizes"].clone(), is_told)
    };
    // the switch alone brings it, and the range only makes it worse
    let of_switch = hint(&|flag, reach| (flag == 0.0).then_some((10.0 * reach, 10.0)));
    assert_eq!(of_switch, ("flag=false reach=6mm".into(), false));
    // either brings it alone
    let of_either = hint(&|flag, reach| {
        let width = if flag == 0.0 { 20.0 } else { 10.0 };
        (flag == 0.0 || reach > 4.0).then_some((width, width))
    });
    assert_eq!(of_either, ("flag=false".into(), false));
    // it takes both
    let of_both = hint(&|flag, reach| (flag == 0.0).then(|| beyond(4.0, reach, 10.0)).flatten());
    assert_eq!(of_both, ("flag=false reach=6mm".into(), true));
}

/// A warning about something else, with so many square millimeters
fn other_warning(area_mm2: f64) -> Answer {
    let mut own = overhang_warning(area_mm2, 10.0);
    own.text = format!("warning: a bridge of {area_mm2} mm2 is in the air");
    own
}

#[test]
fn a_value_that_the_input_does_not_take_is_no_failure_between_the_ends() {
    let breaks_type = || Outcome::BreaksType {
        why: "error[refinement_failed]: it does not satisfy `Step`".into(),
    };
    let by_rule = || ruled_out("reach % 1mm == 0mm", &["reach"]);
    for refusal in [&breaks_type as &dyn Fn() -> Outcome, &by_rule] {
        // whole sizes, and then multiples of 0.4
        for (step, high, start, place) in [
            (1.0, "6mm", 1.0, ("1mm", "2mm")),
            (1.0, "60mm", 17.5, ("17mm", "18mm")),
            (0.4, "6mm", 3.0, ("2.8mm", "3.2mm")),
        ] {
            let inputs = [length("reach", "1mm", "1mm", high)];
            let rule = |size: Sizes<'_>| {
                let steps = size("reach") / step;
                if (steps - steps.round()).abs() > 1e-6 {
                    return (refusal(), None);
                }
                (Outcome::Holds, beyond(start, size("reach"), 10.0))
            };
            let (ends, builds) = ledge(&inputs, Tries::default(), rule);
            assert!(ends.is_good());
            assert_eq!(ends.fails_inside(), None, "{}", text(&ends));
            assert!(
                !text(&ends).contains("inside the ranges"),
                "{}",
                text(&ends)
            );
            let told = json_value(&ends);
            assert_eq!(told["fails_inside"], serde_json::json!([]));
            assert_eq!(told["refused_inside"], serde_json::json!([]));
            let onset = &told["warnings"][0]["onset"];
            assert_eq!(
                (&onset["clean"], &onset["warns"]),
                (&place.0.into(), &place.1.into()),
                "{builds:?}"
            );
        }
    }

    // an end offers a size that the input does not take, which stays a failure
    let inputs = [length("reach", "1mm", "1mm", "5.5mm")];
    let (ends, _) = ledge(&inputs, Tries::default(), |_| (breaks_type(), None));
    assert!(!ends.is_good());
    assert_eq!(ends.failures(), "1 of 1 end failed");
    assert!(text(&ends).contains("\nfails with reach=5.5mm\n"));
    assert_eq!(json_value(&ends)["alone"][0]["result"], "fails");
}

#[test]
fn a_build_that_holds_shows_what_the_warning_of_a_failing_one_does_not_need() {
    let inputs = [
        length("a", "1mm", "1mm", "3mm"),
        length("b", "1mm", "1mm", "3mm"),
        length("c", "1mm", "1mm", "3mm"),
        length("reach", "1mm", "1mm", "6mm"),
    ];
    // all high is the only combination within the builds
    let tries = Tries {
        most: 1,
        ..Tries::default()
    };
    let warned = Some((60.0, 10.0));
    let worst = |rule: &dyn Fn([f64; 4]) -> (Outcome, Option<(f64, f64)>)| {
        let names = ["a", "b", "c", "reach"];
        let (ends, _) = ledge(&inputs, tries, |size| rule(names.map(size)));
        let warning = json_value(&ends)["warnings"][0].clone();
        let sizes = warning["worst"]["sizes"].clone();
        (sizes, warning["worst_inputs_verified"] == true)
    };
    let of_failing = worst(&|own| match own {
        [3.0, 3.0, 3.0, 6.0] => (fails(), warned),
        [1.0, 3.0, 3.0, 6.0] => (Outcome::Holds, warned),
        _ => (Outcome::Holds, None),
    });
    assert_eq!(of_failing, ("b=3mm c=3mm reach=6mm".into(), true));
    // one that fails says nothing about one that holds
    let of_holding = worst(&|own| match own {
        [3.0, 3.0, 3.0, 6.0] => (Outcome::Holds, warned),
        [1.0, 3.0, 3.0, 6.0] => (fails(), warned),
        _ => (Outcome::Holds, None),
    });
    assert_eq!(of_holding, ("a=3mm b=3mm c=3mm reach=6mm".into(), false));
    // that goes for the one that is left too
    let of_both = worst(&|own| match own {
        [3.0, 3.0, 3.0, 6.0] => (fails(), warned),
        [1.0, 3.0, 3.0, 6.0] => (Outcome::Holds, warned),
        [1.0, 1.0, 3.0, 6.0] => (fails(), warned),
        _ => (Outcome::Holds, None),
    });
    assert_eq!(of_both, ("b=3mm c=3mm reach=6mm".into(), false));
}

#[test]
fn the_worst_size_is_the_worst_one_that_was_built() {
    let inputs = [
        length("x", "-10mm", "-10mm", "9.4mm"),
        length("wide", "10mm", "10mm", "20mm"),
    ];
    // the ledge is longest in the middle
    let area = |size: Sizes<'_>| {
        let x = size("x");
        (x > -6.0).then(|| (if x == 9.4 { 40.0 } else { 110.0 - x.abs() }, 10.0))
    };
    let (ends, builds) = ledge(&inputs, Tries::default(), |size| {
        (Outcome::Holds, area(size))
    });
    assert!(
        builds.contains(&vec![("x".into(), "0mm".into())]),
        "{builds:?}"
    );
    let warning = &json_value(&ends)["warnings"][0];
    assert_eq!(warning["first"]["sizes"], "x=9.4mm");
    assert_eq!(
        (&warning["worst"]["sizes"], &warning["worst"]["measured"]),
        (&"x=0mm".into(), &"110mm2".into())
    );
    assert_eq!(warning["worst_inputs_verified"], true);
    let line = ", worst with x=0mm: 110mm2 ";
    assert!(text(&ends).contains(line), "{}", text(&ends));

    // the same for a warning that the sizes as given have and no end does
    let (ends, _) = warning_between(&inputs);
    let line = "\nwarns overhang:post at 1 of 4 sizes, worst with x=0mm, where it is 110mm2 and should be at most 1mm2, as above\n";
    assert!(text(&ends).contains(line), "{}", text(&ends));
}

/// A warning as given that is worse in the middle and gone at the ends, where another one comes
fn warning_between(inputs: &[InputInfo]) -> (Ends, Vec<Moved>) {
    warned_ends(
        inputs,
        Tries::default(),
        vec![other_warning(20.0)],
        |size| match size("x") {
            9.4 => (Outcome::Holds, vec![overhang_warning(40.0, 10.0)]),
            -10.0 => (Outcome::Holds, Vec::new()),
            x => (Outcome::Holds, vec![other_warning(110.0 - x.abs())]),
        },
    )
}

#[test]
fn a_warning_that_only_a_size_between_the_ends_has_is_told_apart() {
    let inputs = [length("x", "1mm", "1mm", "6mm")];
    let rule = |size: Sizes<'_>| {
        let x = size("x");
        let hangs = beyond(4.0, x, 10.0).map(|(area, width)| overhang_warning(area, width));
        let bridge = (x > 2.0 && x < 5.0).then(|| other_warning(100.0 * x));
        (Outcome::Holds, hangs.into_iter().chain(bridge).collect())
    };
    let (ends, builds) = warned_ends(&inputs, Tries::default(), Vec::new(), rule);
    assert!(ends.is_good());
    assert_eq!((ends.new_warnings(), ends.warnings_inside()), (1, 1));
    let told = json_value(&ends);
    assert_eq!(told["warnings"].as_array().map(Vec::len), Some(1));
    let inside = &told["warns_inside"];
    assert_eq!(inside.as_array().map(Vec::len), Some(1), "{inside}");
    // the worst one that was built
    let built = builds.iter().map(|own| {
        let size = Quantity::parse(&own[0].1).expect("a size");
        (size.in_usual_unit().0, own[0].1.as_str())
    });
    let worst = built.filter(|own| own.0 < 5.0);
    let (x, written) = worst.max_by(|a, b| a.0.total_cmp(&b.0)).expect("a build");
    assert_eq!(inside[0]["sizes"], format!("x={written}"));
    let line = format!(
        "\nwarns inside the ranges with x={written}: overhang:post: {}mm2 ",
        100.0 * x
    );
    assert!(text(&ends).contains(&line), "{}", text(&ends));
}

#[test]
fn the_search_for_one_warning_tells_where_another_begins() {
    let inputs = [length("x", "1mm", "1mm", "6mm")];
    let rule = |size: Sizes<'_>| {
        let x = size("x");
        let is_hanging = x > 4.0 || (1.9..2.5).contains(&x);
        let hangs = is_hanging.then(|| overhang_warning(x * 10.0, 10.0));
        let bridge = (x > 2.1).then(|| other_warning(x * 10.0));
        (Outcome::Holds, hangs.into_iter().chain(bridge).collect())
    };
    let (ends, _) = warned_ends(&inputs, Tries::default(), Vec::new(), rule);
    let warnings = &json_value(&ends)["warnings"];
    for own in warnings.as_array().expect("a list") {
        let value = |which: &str| {
            let size = own["onset"][which].as_str().expect("a size");
            Quantity::parse(size).expect("a size").in_usual_unit().0
        };
        assert!(
            value("clean") < value("warns") && value("warns") < 2.5,
            "{own}"
        );
    }
}

#[test]
fn what_the_model_refuses_between_the_ends_is_told_unless_an_end_says_it() {
    let refusal = |at_low: bool| {
        let inputs = [length("x", "3mm", "1mm", "9mm")];
        let rule = |size: Sizes<'_>| match size("x") {
            x if x > 4.0 && x < 8.0 || at_low && x == 1.0 => (refused("x has no room"), None),
            x => (Outcome::Holds, beyond(8.5, x, 10.0)),
        };
        let (ends, _) = ledge(&inputs, Tries::default(), rule);
        assert!(ends.is_good());
        assert_eq!(ends.fails_inside(), None);
        let told = json_value(&ends)["refused_inside"].as_array().map(Vec::len);
        (text(&ends), told)
    };
    let line = "\nthe model refuses it inside the ranges with x=6mm: x has no room\n";
    let (text, told) = refusal(false);
    assert!(text.contains(line) && told == Some(1), "{text}");
    let (text, told) = refusal(true);
    assert!(
        !text.contains("inside the ranges") && told == Some(0),
        "{text}"
    );
}
