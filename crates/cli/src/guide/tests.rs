use super::pages::{About, Pages};
use super::words::Words;
use super::{Found, Guide, MOST_NAMED, Told, calls_of, focus};

fn guide(more: &[(&'static str, &'static str)]) -> Guide {
    let mut pages = Vec::from(include!(concat!(env!("OUT_DIR"), "/pages.rs")));
    pages.extend(more);
    Guide {
        pages: Pages::of(&pages),
        calls: calls_of(None),
    }
}

/// What a caller gets who writes a text as loose words
fn asked<'a>(guide: &'a Guide, text: &str) -> Vec<Told<'a>> {
    let words: Vec<String> = text.split_whitespace().map(str::to_string).collect();
    let topics = guide.topics(&words);
    let found = topics.iter().map(|own| guide.find(own));
    found
        .filter_map(|own| match own {
            Found::Told(told) => Some(told),
            Found::Nothing(_) => None,
        })
        .collect()
}

/// The names of all sections in an answer, the one with its text first
fn names(told: &Told) -> Vec<String> {
    let whole = told.whole.iter().map(|own| own.section);
    let all = whole.chain(told.named.iter().copied());
    all.map(|own| own.name.clone()).collect()
}

/// Letters, digits and blanks, as somebody types who has not read the title
fn plain(title: &str) -> String {
    let kept = title.to_lowercase();
    let kept = kept
        .chars()
        .map(|own| if own.is_alphanumeric() { own } else { ' ' });
    kept.collect()
}

#[test]
fn every_section_about_models_is_found_by_the_words_of_its_title() {
    let guide = guide(&[]);
    let mut count = 0;
    let sections = guide.pages.all().iter();
    for section in sections.filter(|own| own.about == About::Models && !own.is_page()) {
        count += 1;
        let told = asked(&guide, &plain(section.title));
        let [told] = &told[..] else {
            panic!("{}: {} answers", section.name, told.len());
        };
        let names = names(told);
        // the ones that share a title stand together at the start
        let same = guide.pages.all().iter();
        let same = same
            .filter(|own| own.title.eq_ignore_ascii_case(section.title))
            .count();
        let at = names.iter().position(|own| *own == section.name);
        assert!(
            at.is_some_and(|at| at < same.max(1)),
            "{}: {names:?}",
            section.name
        );
    }
    assert!(count > 35, "{count}");
}

/// A page as somebody may add it to docs, without a word about it in this program
const RECIPES: &str = r#"# Recipes

What comes up in most parts.

## A clip for a cable

It opens by 0.4 mm:

```fcad
let open = outline.taper_by(two: 2)?.taper_by(two: 1)?
```

## How do I make it?

## A clip for a cable
"#;

#[test]
fn a_new_page_is_found_by_its_titles_and_by_the_calls_in_it() {
    let guide = guide(&[("clips.md", RECIPES)]);
    for words in [
        "a clip for a cable",
        "cable clip",
        "clips for cables",
        "Cable-clip",
    ] {
        let told = asked(&guide, words);
        let whole = told[0].whole.as_ref().expect("the text of the section");
        assert_eq!(whole.section.name, "clips.md#a-clip-for-a-cable", "{words}");
        assert!(whole.text.contains("It opens by 0.4 mm"), "{words}");
        // the second one with this title, by the name that GitHub gives it
        assert_eq!(told[0].named[0].name, "clips.md#a-clip-for-a-cable-1");
        assert!(told[0].named.len() <= MOST_NAMED + 1);
    }
    // a title of words that say nothing elsewhere
    let told = asked(&guide, "how do I make it");
    assert_eq!(names(&told[0]), ["clips.md#how-do-i-make-it"]);
    // a name of a call, which stands in no other section
    let told = asked(&guide, "taper_by");
    assert_eq!(names(&told[0])[0], "clips.md#a-clip-for-a-cable");
}

#[test]
fn start_lists_current_cli_subcommands_and_cad_flags() {
    let guide = guide(&[]);
    let answer = guide.start(false);
    for expected in [
        "feruscad check part.fcad",
        "feruscad test part.fcad",
        "feruscad look part.fcad",
        "feruscad export part.fcad",
        "--step-schema ap242",
        "--cad-part NAME",
        "--cad-history strict|allow-fixed",
        "feruscad ready part.fcad",
        "feruscad slice part.fcad",
        "feruscad optimize part.fcad",
        "feruscad formats | inspect FILE | convert FILE",
    ] {
        assert!(
            answer.text.contains(expected),
            "missing {expected:?} in start guide:\n{}",
            answer.text
        );
    }
}

#[test]
fn guide_finds_onboarding_conversion_and_cad_export_topics() {
    let guide = guide(&[]);
    for (query, expected_section) in [
        ("editable cad", "convert.md#editable-cad-export-from-fcad"),
        ("browser vs local cli", "convert.md#browser-vs-local-cli"),
        ("common refusals", "convert.md#common-refusals-and-fixes"),
        ("optimize a design", "command.md#optimize-a-design"),
        (
            "slice a verified design",
            "command.md#slice-a-verified-design",
        ),
        ("agents.md", "agents.md"),
    ] {
        let told = asked(&guide, query);
        assert!(!told.is_empty(), "no answer for {query:?}");
        let all = names(&told[0]);
        assert!(
            all.iter().any(|name| name == expected_section),
            "{query:?} did not include {expected_section:?}: {all:?}"
        );
    }
}

#[test]
fn plain_questions_about_assembly_lead_to_its_checks() {
    let guide = guide(&[]);
    let together = "motion.md#how-parts-go-together";
    let order = "motion.md#the-order-of-assembly";
    let install = "motion.md#install-or-assemble-a-part-among-existing-ones";
    let tool = "hardware.md#tool-access-and-room-for-a-screwdriver";
    for (query, first) in [
        ("can this part be put in place", together),
        ("how parts go together", together),
        ("how do parts go together", together),
        ("put parts together", together),
        ("assembly order", order),
        ("assembly check", order),
        ("install part", install),
        ("assemble", install),
        ("tool access", tool),
        ("screwdriver", tool),
        ("screwdriver room", tool),
        ("screwdriver access", tool),
        (
            "insert part",
            "motion.md#insert-a-part-from-above-or-at-an-angle",
        ),
        (
            "remove screw",
            "motion.md#service-order-and-how-to-remove-a-screw",
        ),
        (
            "service order",
            "motion.md#service-order-and-how-to-remove-a-screw",
        ),
        ("can a screwdriver reach the screw", tool),
    ] {
        let told = asked(&guide, query);
        let [told] = &told[..] else {
            panic!("{query}: {} answers", told.len());
        };
        let names = names(told);
        assert_eq!(names[0], first, "{query}: {names:?}");
    }
    let text = |name: &str| &guide.pages.named(name).expect("a section").text;
    for name in [together, order] {
        assert!(text(name).contains("`assembly_order`"), "{name}");
    }
    assert!(text(tool).contains("`check_fastener`"));
}

#[test]
fn a_title_counts_by_how_much_of_it_a_question_asks_for() {
    let asked = Words::key("tool access");
    assert_eq!(focus("Access of the tools", &asked), 1.0);
    assert_eq!(focus("Limits", &asked), 0.0);
    let (narrow, wide) = (
        focus("Tool access", &asked),
        focus("Insertion, tool access and removal", &asked),
    );
    assert!(narrow > wide && wide > 0.0, "{narrow} {wide}");
}
