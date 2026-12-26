//! Writes whole files and reads them back

use eyre::{OptionExt, Result};
use sldprt_trial::author::{plate, seed_container};
use sldprt_trial::container::{Container, Padding};
use sldprt_trial::ir::Plate;

const TREE: &str = "Contents/Config-0-ResolvedFeatures";

fn text(container: &Container, stream: &str) -> Result<String> {
    // these streams have one byte before the XML
    let bytes = container
        .stream(stream)?
        .get(1..)
        .ok_or_eyre("the stream is empty")?;
    Ok(std::str::from_utf8(bytes)?.to_owned())
}

/// The numbers after each `<Dimension …>` of the search list, in its order
fn dimensions(keywords: &str) -> Vec<&str> {
    let values = keywords
        .split("<Dimension ")
        .skip(1)
        .filter_map(|rest| rest.split_once('>'));
    values
        .filter_map(|(_, rest)| rest.split_once('<'))
        .map(|(value, _)| value.trim_start_matches("&lt;MOD-DIAM&gt;"))
        .collect()
}

fn changed(from: &Container, to: &Container) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for name in from.names() {
        if from.stream(name)? != to.stream(name)? {
            names.push(name.to_owned());
        }
    }
    Ok(names)
}

#[test]
fn a_container_comes_back_the_same_with_and_without_padding() -> Result<()> {
    let seed = seed_container()?;
    let count = seed.names().count();
    assert_eq!(count, 43);
    for (padding, len) in [(Padding::Keep, 42219), (Padding::Drop, 40080)] {
        let bytes = seed.write(padding)?;
        assert_eq!(bytes.len(), len);
        let back = Container::read(&bytes)?;
        assert_eq!(back.names().count(), count);
        assert_eq!(changed(&seed, &back)?, Vec::<String>::new());
    }
    Ok(())
}

#[test]
fn a_plate_changes_only_the_tree_and_the_streams_that_list_it() -> Result<()> {
    let seed = seed_container()?;
    let file = Container::read(&plate(&Plate::benchmark())?.write(Padding::Keep)?)?;
    let mut changed = changed(&seed, &file)?;
    changed.sort_unstable();
    let expected = [
        "Contents/Config-0",
        "Contents/Config-0-ModelHeader",
        TREE,
        "Header2",
        "swXmlContents/Features",
        "swXmlContents/KeyWords",
    ];
    assert_eq!(changed, expected);
    assert_eq!(
        file.stream("Header2")?,
        file.stream("Contents/Config-0-ModelHeader")?
    );
    // one node more than the seed, for the fillet
    assert_eq!(seed.stream(TREE)?[4..6], [0x15, 0]);
    assert_eq!(file.stream(TREE)?[4..6], [0x16, 0]);

    let keywords = text(&file, "swXmlContents/KeyWords")?;
    assert_eq!(
        dimensions(&keywords),
        ["12", "3", "60", "40", "10", "30", "20"]
    );
    assert!(text(&file, "swXmlContents/Features")?.contains("swConfigurationNeedsUpdate=\"YES\""));
    Ok(())
}

#[test]
fn the_sizes_come_from_the_plate() -> Result<()> {
    let file = plate(&Plate::second())?;
    let keywords = text(&file, "swXmlContents/KeyWords")?;
    assert_eq!(
        dimensions(&keywords),
        ["7", "2", "80", "25", "6", "15", "10"]
    );
    // before the features there are the planes, which keep the display size of the seed
    let tree = &file.stream(TREE)?[6053..];
    let count = |value: f64| {
        tree.windows(8)
            .filter(|window| **window == value.to_le_bytes())
            .count()
    };
    // sizes of the benchmark and of the seed are gone, and the thickness is there: its value, its box and its display
    assert_eq!([0.02, 0.06, 0.012].map(count), [0, 0, 0]);
    assert!(count(0.007) >= 3, "{}", count(0.007));
    Ok(())
}
