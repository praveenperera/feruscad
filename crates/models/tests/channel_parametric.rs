//! Whole channel geometry before printing in pieces.

mod support;

use feruscad::{Formula, Printer, degrees};
use feruscad_models::Channel;
use support::{captured, edit, key, read, rebuilds_as};

#[test]
fn whole_channel_edits() {
    for tails in [false, true] {
        let channel = Channel { tails, ..read(&[]) };
        let design = channel.parametric(&Printer::unmeasured()).unwrap();
        let mut omissions =
            vec!["part channel: it is whole in the model, without the seams that split it"];
        if !tails {
            omissions.push("part channel: the model has no option `most_reach`");
        }
        let model = captured(design.to_parametric().unwrap(), &omissions);
        let before = rebuilds_as(&model, &channel);
        for (name, size) in [
            ("radius", 650.0),
            ("width", 70.0),
            ("height", 40.0),
            ("floor", 8.0),
            ("wall", 5.0),
        ] {
            let expected = Channel {
                tails,
                ..read(&[format!("{name}={size}mm")])
            };
            rebuilds_as(&edit(&before, name, size), &expected);
        }
        for turn in [20.0, 90.0] {
            let edited = before
                .with_parameter(&key("turn"), Formula::degrees(turn))
                .unwrap();
            rebuilds_as(
                &edited,
                &Channel {
                    turn: degrees(turn),
                    ..channel
                },
            );
        }
    }
}
