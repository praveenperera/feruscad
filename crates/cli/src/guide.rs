//! Answers from the pages of the guide, the list of calls and the explanations of errors, without the rest of them

mod pages;
mod words;

use std::cmp::Reverse;
use std::fmt::Write as _;

use feruscad_lang::diagnostic::Code;
use feruscad_lang::json::Json;
use feruscad_lang::{CallInfo, Explanation, calls as calls_of, explain, known_elsewhere};

use crate::args::GuideArgs;
use crate::look::{explanation_fields, explanation_text};
use crate::show::line;
use crate::{Answer, End};
use pages::{About, Pages, Section};
use words::{Fit, Words, alike, name_of};

/// A longer answer would cost its reader more than a second question
const MOST: usize = 6000;
/// The most of all answers to one command
const MOST_OF_ALL: usize = 12_000;
/// Calls that one answer lists
const MOST_CALLS: usize = 8;
/// Sections that one answer names without their texts
const MOST_NAMED: usize = 7;

/// What there is about a topic
enum Found<'a> {
    Told(Told<'a>),
    /// Nothing, and what is most like it
    Nothing(Told<'a>),
}

#[derive(Default)]
struct Told<'a> {
    codes: Vec<Explanation>,
    /// What to write instead of a name from elsewhere
    advice: Option<&'static str>,
    calls: Vec<CallInfo>,
    /// How many more calls fit
    more_calls: usize,
    /// Words that nothing has, so that the rest is no answer to them
    unknown: Vec<String>,
    whole: Option<Whole<'a>>,
    named: Vec<&'a Section>,
}

/// A section with its text
struct Whole<'a> {
    section: &'a Section,
    text: String,
}

/// A topic that got no answer, because the ones before it took all the room
struct LeftOut(String);

struct Guide {
    pages: Pages,
    calls: Vec<CallInfo>,
}

pub fn guide(args: &GuideArgs) -> Answer {
    let guide = Guide {
        pages: Pages::read(),
        calls: calls_of(None),
    };
    let topics = guide.topics(&args.words);
    if topics.is_empty() {
        return guide.start(args.json);
    }
    let mut room = MOST_OF_ALL;
    let mut answers = Vec::new();
    let mut left = Vec::new();
    for topic in topics {
        let found = guide.find(&topic);
        let size = found.text(&topic).len();
        // a short answer behind a long one still goes along
        if size > room {
            left.push(LeftOut(topic));
            continue;
        }
        room -= size;
        answers.push((topic, found));
    }
    let is_found = answers
        .iter()
        .all(|(_, found)| matches!(found, Found::Told(_)));
    // a reader that takes the exit code for the answer has to notice what is missing
    let end = if is_found && left.is_empty() {
        End::Done
    } else {
        End::Failed
    };
    let text = if args.json {
        json(&answers, &left, end)
    } else {
        let texts: Vec<String> = answers
            .iter()
            .map(|(topic, found)| found.text(topic))
            .collect();
        let mut text = texts.join("\n");
        if !left.is_empty() {
            let topics: Vec<String> = left.iter().map(|own| quoted(&own.0)).collect();
            let topics = topics.join(" ");
            let _ = writeln!(
                text,
                "\nThere was no room for the rest, so ask again: feruscad guide {topics}"
            );
        }
        text
    };
    Answer { text, end }
}

impl Guide {
    /// Each name, section or quoted text is a topic. Loose words are one topic together, as in: feruscad guide round edges
    fn topics(&self, words: &[String]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut loose: Option<usize> = None;
        for word in words {
            let word = word.split_whitespace().collect::<Vec<_>>().join(" ");
            if word.is_empty() {
                continue;
            }
            let is_own = word.contains(['_', '.', '#', '(', '[', ' ']) || self.is_type(&word);
            match loose {
                _ if is_own => out.push(word),
                Some(at) => {
                    out[at].push(' ');
                    out[at].push_str(&word);
                }
                None => {
                    loose = Some(out.len());
                    out.push(word);
                }
            }
        }
        out
    }

    /// Whether calls name this word as a type, such as `Solid`
    fn is_type(&self, word: &str) -> bool {
        let is_large = word.chars().next().is_some_and(char::is_uppercase);
        is_large
            && self.calls.iter().any(|own| {
                let mut words = own.signature.split(|own: char| !own.is_alphanumeric());
                words.any(|own| own == word)
            })
    }

    /// Whether some call takes or gives values of this type. A case has a dot in front of it
    fn has_values_of(&self, name: &str) -> bool {
        let is_word = |own: char| own.is_alphanumeric();
        let is_large = name.chars().next().is_some_and(char::is_uppercase);
        is_large
            && self.calls.iter().any(|own| {
                let mut places = own.signature.match_indices(name);
                places.any(|(at, _)| {
                    let (before, after) = (&own.signature[..at], &own.signature[at + name.len()..]);
                    !before.is_empty()
                        && !before.ends_with(|own| own == '.' || is_word(own))
                        && !after.starts_with(is_word)
                })
            })
    }

    fn find(&self, topic: &str) -> Found<'_> {
        let topic = topic.replace('`', "");
        if let Some(name) = page_name(&topic) {
            return self.section(name);
        }
        let codes = codes_in(&topic);
        let (calls, more_calls) = self.calls_named(&topic);
        if !codes.is_empty() || !calls.is_empty() {
            let asked = codes.first().map_or(topic.as_str(), |own| own.code);
            let mut named: Vec<_> = self.titled(&topic).collect();
            // Stemming can reduce a compound name to a single word. Keep all
            // its parts so that "line_to_line" cannot match "What the lines do".
            if topic.contains('_') {
                named.retain(|own| topic.split('_').all(|part| title_has(own.title, part)));
            }
            for section in self.with_name(asked, 3) {
                if !named.contains(&section) {
                    named.push(section);
                }
            }
            // A literal model heading can beat a Rust title found only by stemming
            // ("The order of assembly" ahead of "Assemblies").
            if named.first().is_some_and(|own| {
                own.about == About::Library && !Words::same_title(own.title, &topic)
            }) {
                named.sort_by_key(|own| {
                    own.about != About::Models || own.is_page() || !title_has(own.title, asked)
                });
            }
            return Found::Told(Told {
                named,
                codes,
                calls,
                more_calls,
                ..Told::default()
            });
        }
        let name = the_name(&topic);
        let advice = name.and_then(known_elsewhere);
        // words would find something else than a name with a mistake
        let is_name = name.is_some_and(|own| own.contains(['_', '.', '(']));
        let by_name = if is_name {
            self.with_name(&topic, 3)
        } else {
            Vec::new()
        };
        if is_name && by_name.is_empty() {
            return match advice {
                Some(_) => Found::Told(Told {
                    advice,
                    ..Told::default()
                }),
                None => self.nothing(&topic),
            };
        }
        match self.words(&topic) {
            Some(mut told) => {
                told.named.retain(|own| !by_name.contains(own));
                told.named.splice(0..0, by_name);
                Found::Told(Told { advice, ..told })
            }
            None if advice.is_some() => Found::Told(Told {
                advice,
                ..Told::default()
            }),
            None => self.nothing(&topic),
        }
    }

    /// A section by its name. One that the page does not have gives those that it has
    fn section(&self, name: &str) -> Found<'_> {
        if let Some(section) = self.pages.named(name) {
            return Found::Told(self.whole(section));
        }
        let page = name.split('#').next().unwrap_or_default();
        match self.pages.named(page) {
            Some(first) => Found::Nothing(Told {
                named: self.pages.below(first).collect(),
                ..Told::default()
            }),
            None => Found::Nothing(Told {
                named: self
                    .pages
                    .all()
                    .iter()
                    .filter(|own| own.is_page())
                    .collect(),
                ..Told::default()
            }),
        }
    }

    /// The section with all below it, or with their names when that is too long
    fn whole<'a>(&'a self, section: &'a Section) -> Told<'a> {
        let below: Vec<&Section> = self.pages.below(section).collect();
        let mut text = section.text.clone();
        text.extend(below.iter().map(|own| own.text.as_str()));
        let mut named = Vec::new();
        if text.len() > MOST {
            text.clone_from(&section.text);
            named = below;
        }
        Told {
            whole: Some(Whole { section, text }),
            named,
            ..Told::default()
        }
    }

    /// The calls of exactly this name, or those of a type, and how many more there are
    fn calls_named(&self, topic: &str) -> (Vec<CallInfo>, usize) {
        let Some(name) = the_name(topic) else {
            return (Vec::new(), 0);
        };
        let full = name.split('(').next().unwrap_or_default();
        let short = full.rsplit('.').next().unwrap_or_default();
        let named = |is_it: &dyn Fn(&CallInfo) -> bool| -> Vec<CallInfo> {
            self.calls
                .iter()
                .filter(|own| is_it(own))
                .cloned()
                .collect()
        };
        // Hole.Through is one case, and `through` can be in several types
        let mut found = named(&|own| own.signature.split(['(', ':']).next() == Some(full));
        if found.is_empty() {
            found = named(&|own| name_of(own) == short);
        }
        // Solid is a type, and also a case of another one
        if self.has_values_of(name) || (found.is_empty() && self.is_type(name)) {
            let own = calls_of(Some(name)).into_iter();
            let own: Vec<CallInfo> = own.filter(|own| !found.contains(own)).collect();
            found.extend(own);
        }
        let more = found.len().saturating_sub(MOST_CALLS);
        found.truncate(MOST_CALLS);
        (found, more)
    }

    /// The sections whose title is this topic
    fn titled(&self, topic: &str) -> impl Iterator<Item = &Section> {
        let key = Words::key(topic);
        let all = self.pages.all().iter();
        let mut matching: Vec<_> = all
            .filter(|own| !key.is_empty() && Words::key(own.title) == key)
            .collect();
        matching.sort_by_key(|own| {
            let is_same = Words::same_title(own.title, topic);
            (!is_same, Reverse(words_in_both(own.title, topic)))
        });
        matching.into_iter()
    }

    /// Prefer examples of a call and headings about the concept to mentions in prose.
    fn with_name(&self, name: &str, most: usize) -> Vec<&Section> {
        let explicit = name.contains('(');
        let name = name.split('(').next().unwrap_or_default();
        let is_word = |own: char| own.is_alphanumeric() || own == '_';
        let mut found = Vec::new();
        let mut examples = 0;
        let mut examples_with_call = 0;
        for section in self.pages.all() {
            let text = section.text.as_str();
            let mut mentions = 0;
            let mut calls = 0;
            let mut with_args = 0;
            for (at, _) in text.match_indices(name) {
                let after = &text[at + name.len()..];
                if text[..at].ends_with(is_word) || after.starts_with(is_word) {
                    continue;
                }
                mentions += 1;
                if let Some(rest) = after.strip_prefix('(') {
                    calls += 1;
                    with_args += usize::from(!rest.starts_with(')'));
                }
            }
            if text.contains("```fcad") {
                examples += 1;
                examples_with_call += usize::from(calls > 0);
            }
            if mentions > 0 {
                found.push((section, mentions, calls, with_args));
            }
        }

        // A bare word may name a concept. Let its most substantial heading
        // compete with examples. For calls in most models, use discussion
        // throughout the section instead, since the call itself tells us little.
        let common = examples_with_call * 2 > examples;
        let heading = name.replace('_', "-");
        let plural = format!("{heading}s");
        let concept = found
            .iter()
            .filter(|(own, ..)| {
                !explicit
                    && own.about == About::Models
                    && !own.is_page()
                    && (common || title_has(own.title, &heading) || title_has(own.title, &plural))
            })
            .max_by_key(|(_, mentions, calls, _)| (*mentions, *calls))
            .map(|&(own, ..)| own);
        // Multiple worked calls outrank a single use or repeated empty getters.
        found.sort_by_key(|&(own, mentions, calls, with_args)| {
            let about_topic = Some(own) == concept;
            (
                own.about,
                !about_topic && with_args < 2,
                !about_topic && calls == 0,
                Reverse(mentions),
                Reverse(calls),
            )
        });
        found.into_iter().take(most).map(|(own, ..)| own).collect()
    }

    /// What fits some words. The section that has them as its title comes with its text, or one that fits much better than all others
    fn words(&self, topic: &str) -> Option<Told<'_>> {
        let mut titled = self.titled(topic);
        let first = titled.next().map(|own| {
            let mut told = self.whole(own);
            told.named.extend(titled);
            told
        });
        let Some(words) = Words::of(topic) else {
            return first;
        };
        let mut fits = words.sections(&self.pages);
        sort_by_focus(&mut fits, topic);
        let mut calls = words.calls(&self.calls);
        if first.is_none() && fits.is_empty() && calls.is_empty() {
            return None;
        }
        let more_calls = calls.len().saturating_sub(MOST_CALLS);
        calls.truncate(MOST_CALLS);
        let best = fits.first().map_or(0.0, |own| own.points);
        let mut named = fits.iter().filter(|own| own.points > best / 5.0);
        let clear = || {
            // its own text stands above, so the list goes on behind it
            let own = words.is_clear(&fits).then(|| named.next()).flatten();
            own.map(|own| self.whole(own.section))
        };
        let mut told = first.or_else(clear).unwrap_or_default();
        let whole = told.whole.as_ref().map(|own| own.section);
        for own in named.take(MOST_NAMED) {
            if Some(own.section) != whole && !told.named.contains(&own.section) {
                told.named.push(own.section);
            }
        }
        // the calls are beside the question when a section answers it
        let size = told.whole.as_ref().map_or(0, |own| own.text.len());
        if size < MOST / 2 {
            told.calls = calls;
            told.more_calls = more_calls;
        } else {
            told.more_calls = more_calls + calls.len();
        }
        told.unknown = words.unknown(&self.pages, &self.calls);
        Some(told)
    }

    /// The names that are most like the topic
    fn nothing(&self, topic: &str) -> Found<'_> {
        let name = the_name(topic).map_or(topic, |own| {
            let own = own.split('(').next().unwrap_or_default();
            own.rsplit('.').next().unwrap_or_default()
        });
        let mut calls: Vec<(f64, &CallInfo)> = self
            .calls
            .iter()
            .map(|own| (alike(name, name_of(own)), own))
            .filter(|(points, _)| *points > 0.0)
            .collect();
        calls.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut named: Vec<(f64, &Section)> = self
            .pages
            .all()
            .iter()
            .map(|own| (alike(name, own.title), own))
            .filter(|(points, _)| *points > 0.0)
            .collect();
        named.sort_by(|a, b| b.0.total_cmp(&a.0));
        Found::Nothing(Told {
            calls: calls
                .into_iter()
                .take(3)
                .map(|(_, own)| own.clone())
                .collect(),
            named: named.into_iter().take(3).map(|(_, own)| own).collect(),
            ..Told::default()
        })
    }

    /// What there is to ask for
    fn start(&self, json: bool) -> Answer {
        let text = if json {
            let rows = self.pages.all().iter();
            let rows = rows.map(|own| section_json(own, None));
            line(vec![
                ("ok", Json::Bool(true)),
                ("sections", Json::List(rows.collect())),
                ("topics", Json::List(Vec::new())),
                ("left_out", Json::List(Vec::new())),
                ("problems", Json::List(Vec::new())),
            ])
        } else {
            let mut text = String::from(
                "feruscad guide WORDS answers one or more of these:
  a task       feruscad guide round edges
  a call       feruscad guide extrude
  a type       feruscad guide Solid
  an error     feruscad guide too_thin, or its whole text in quotes
  a section    feruscad guide faces.md#names

Common commands:
  check        feruscad check part.fcad [--json] [--ends | --all-sizes]
  test         feruscad test part.fcad
  look         feruscad look part.fcad --view iso --cut y=0
  export       feruscad export part.fcad [--only PART]... [--step out.step --step-schema ap242]
  plate        feruscad plate a.3mf:clip b.3mf --out combined.3mf [--viewer v.html --picture p.png]
  editable CAD feruscad export part.fcad --fcstd|--ipt|--sldprt|--f3d OUT [--cad-part NAME] [--cad-history strict|allow-fixed]
  ready        feruscad ready part.fcad [--no-slicer]
  slice        feruscad slice part.fcad --settings-from OLD.gcode.3mf|--printer-profile M --filament-profile F --process-profile P [--set KEY=VALUE] [--out NEW.gcode.3mf]
  optimize     feruscad optimize part.fcad --goal mass --orientations --json
  convert      feruscad formats | inspect FILE | convert FILE --to FORMAT [-o OUT]
",
            );
            for (about, heading) in [
                (About::Models, "To make a model and use this command"),
                (About::Library, "The same steps in a program in Rust"),
                (About::Plans, "What may come one day"),
            ] {
                let _ = writeln!(text, "\n{heading}:");
                let pages = self.pages.all().iter().filter(|own| own.about == about);
                pages.for_each(|own| text.push_str(&section_line(own)));
            }
            text
        };
        Answer {
            text,
            end: End::Done,
        }
    }
}

impl Found<'_> {
    fn text(&self, topic: &str) -> String {
        match self {
            Self::Told(told) => told.text(topic),
            Self::Nothing(near) if near.is_empty() => {
                format!("nothing about {topic:?}. All there is: feruscad guide\n")
            }
            Self::Nothing(near) => {
                format!(
                    "nothing about {topic:?}. The nearest:\n{}",
                    near.text(topic)
                )
            }
        }
    }
}

impl Told<'_> {
    fn is_empty(&self) -> bool {
        self.calls.is_empty() && self.named.is_empty()
    }

    fn text(&self, topic: &str) -> String {
        let mut pieces: Vec<String> = self.codes.iter().map(explanation_text).collect();
        if let Some(advice) = self.advice {
            pieces.push(format!("hint: {advice}\n"));
        }
        if !self.unknown.is_empty() {
            let words = self.unknown.join(", ");
            pieces.push(format!(
                "nothing here has the word {words}, so this is about the rest:\n"
            ));
        }
        if let Some(whole) = &self.whole {
            pieces.push(format!(
                "({})\n{}\n",
                whole.section.name,
                whole.text.trim_end()
            ));
        }
        if !self.named.is_empty() {
            let mut text = String::from("sections:\n");
            for own in &self.named {
                text.push_str(&section_line(own));
            }
            pieces.push(text);
        }
        if !self.calls.is_empty() || self.more_calls > 0 {
            let mut text = String::from("calls:\n");
            for own in &self.calls {
                let _ = writeln!(text, "  {}\n      {}", own.signature, own.doc);
            }
            if self.more_calls > 0 {
                let many = self.more_calls;
                let word = if topic.contains(' ') { "WORD" } else { topic };
                let _ = writeln!(text, "  {many} more, see feruscad calls {word}");
            }
            pieces.push(text);
        }
        pieces.join("\n")
    }
}

/// Puts a section whose title is about the topic before one that shares a common word with it, such as "SolidWorks parts" for
/// a question about parts
fn sort_by_focus(fits: &mut [Fit], topic: &str) {
    let asked = Words::key(topic);
    let weighted = |own: &Fit| own.points * (1.0 + focus(own.section.title, &asked));
    fits.sort_by(|a, b| weighted(b).total_cmp(&weighted(a)));
}

/// The share of words that a title and a question have in common, from 0 to 1 for the same words
fn focus(title: &str, asked: &[String]) -> f64 {
    let title = Words::key(title);
    let is_asked = |own: &&String| asked.iter().any(|word| own.starts_with(word.as_str()));
    let shared = title.iter().filter(is_asked).count();
    2.0 * shared as f64 / (title.len() + asked.len()).max(1) as f64
}

/// A whole word or hyphenated name in a heading, without prefix matching.
fn title_has(title: &str, name: &str) -> bool {
    title
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .any(|word| word.eq_ignore_ascii_case(name))
}

/// How many words of a title a question has as they are written, also those that say nothing by themselves. Of two titles that
/// ask for the same, "how parts go together" is closer to "how do parts go together" than "parts that go together"
fn words_in_both(title: &str, topic: &str) -> usize {
    let is_asked = |own: &&str| topic.split(' ').any(|word| word.eq_ignore_ascii_case(own));
    title.split(' ').filter(is_asked).count()
}

/// The name of a section, as in `docs/faces.md#names`
fn page_name(topic: &str) -> Option<&str> {
    let name = topic.rsplit('/').next()?;
    let page = name.split('#').next()?;
    (!topic.contains(' ') && page.len() > 3 && page.ends_with(".md")).then_some(name)
}

/// The one name that a topic is, with what a model writes behind it
fn the_name(topic: &str) -> Option<&str> {
    let name = topic.split('(').next()?;
    let is_name = |own: char| own.is_alphanumeric() || own == '_' || own == '.';
    (!name.is_empty() && name.chars().all(is_name)).then_some(topic)
}

/// The codes in brackets of a message, or the one that the topic is
fn codes_in(topic: &str) -> Vec<Explanation> {
    let marked = topic.split('[').skip(1);
    let marked = marked.filter_map(|own| own.split(']').next());
    let mut out: Vec<Explanation> = Vec::new();
    for own in marked.chain([topic]).filter_map(explain) {
        if !out.contains(&own) {
            out.push(own);
        }
    }
    out
}

fn section_line(section: &Section) -> String {
    format!("  {}   {}\n", section.name, section.title)
}

/// A topic as a shell takes it
fn quoted(topic: &str) -> String {
    let is_plain = |own: char| own.is_alphanumeric() || matches!(own, '_' | '.' | '-');
    if topic.chars().all(is_plain) {
        topic.into()
    } else {
        format!("'{}'", topic.replace('\'', ""))
    }
}

fn section_json(section: &Section, whole: Option<&Whole>) -> Json {
    let text = whole.map(|own| own.text.as_str());
    Json::Object(vec![
        ("name", section.name.as_str().into()),
        ("title", section.title.into()),
        ("text", Json::text_or_null(text)),
    ])
}

fn json(answers: &[(String, Found)], left: &[LeftOut], end: End) -> String {
    let mut problems = Vec::new();
    let mut topics = Vec::new();
    for (topic, found) in answers {
        let told = match found {
            Found::Told(told) => told,
            Found::Nothing(near) => {
                problems.push(Json::Object(vec![
                    ("code", Code::UnknownTopic.text().into()),
                    ("severity", "error".into()),
                    ("message", format!("nothing about {topic:?}").into()),
                    ("hint", "`calls` and `sections` have the nearest".into()),
                ]));
                near
            }
        };
        let sections = told
            .whole
            .iter()
            .map(|own| section_json(own.section, Some(own)));
        let sections = sections.chain(told.named.iter().map(|own| section_json(own, None)));
        let calls = told.calls.iter().map(|own| {
            Json::Object(vec![
                ("signature", own.signature.as_str().into()),
                ("doc", own.doc.as_str().into()),
            ])
        });
        let codes = told
            .codes
            .iter()
            .map(|own| Json::Object(explanation_fields(own)));
        let unknown = told.unknown.iter().map(|own| own.as_str().into());
        topics.push(Json::Object(vec![
            ("topic", topic.as_str().into()),
            ("found", Json::Bool(matches!(found, Found::Told(_)))),
            ("unknown_words", Json::List(unknown.collect())),
            ("codes", Json::List(codes.collect())),
            ("advice", Json::text_or_null(told.advice)),
            ("sections", Json::List(sections.collect())),
            ("calls", Json::List(calls.collect())),
            ("more_calls", Json::Number(told.more_calls as f64)),
        ]));
    }
    let left = left.iter().map(|own| own.0.as_str().into());
    line(vec![
        ("ok", Json::Bool(end == End::Done)),
        ("sections", Json::List(Vec::new())),
        ("topics", Json::List(topics)),
        ("left_out", Json::List(left.collect())),
        ("problems", Json::List(problems)),
    ])
}

#[cfg(test)]
mod tests;
