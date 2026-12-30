//! Source-free replay of assemblies and surfaces after reopening.
use feruscad_files::parametric::{Formula, Status};
use feruscad_lang::{parametric::lower, source::Source};
use feruscad_project::{
    FileName, Project, ProjectParts, Sources, open_project_bytes, save_project_bytes,
};

#[test]
fn reopen_and_edit() {
    for (text, input, size) in [
        (
            include_str!("../../../models/ladder/worm-box.fcad"),
            "backlash",
            Formula::mm(0.25),
        ),
        (
            include_str!("../../../models/ladder/blower.fcad"),
            "blades",
            Formula::number(8.),
        ),
        (
            include_str!("../../../models/ladder/marble-track.fcad"),
            "high",
            Formula::mm(65.),
        ),
        (
            include_str!("../../../models/ladder/meter-case.fcad"),
            "rib",
            Formula::mm(2.2),
        ),
        (
            include_str!("../../../site/demos/spur-gears/model.fcad"),
            "thickness",
            Formula::mm(9.),
        ),
        (
            include_str!("../../../models/ladder/duct-transition.fcad"),
            "shift",
            Formula::mm(18.),
        ),
        (
            include_str!("../../../models/ladder/scraper-handle.fcad"),
            "waves",
            Formula::mm(1.6),
        ),
        (
            include_str!("../../../site/demos/phone-stand/model.fcad"),
            "angle",
            Formula::degrees(65.),
        ),
        (
            include_str!("../../../site/demos/planetary-gearbox/model.fcad"),
            "backlash",
            Formula::mm(0.32),
        ),
        (
            include_str!("../../../models/ladder/tool-grip.fcad"),
            "length",
            Formula::mm(122.),
        ),
        (
            include_str!("../../../models/ladder/twisted-impeller.fcad"),
            "twist",
            Formula::degrees(26.),
        ),
        (
            include_str!("../../../models/handle.fcad"),
            "edge",
            Formula::mm(1.6),
        ),
        (
            include_str!("../../../models/benchmarks/screw-lid-bin.fcad"),
            "height",
            Formula::mm(40.),
        ),
    ] {
        let source = Source::new("stock.fcad", text);
        let model = lower(&source, "model".parse().unwrap())
            .unwrap()
            .into_complete()
            .unwrap();
        let file: FileName = "stock.fcad".parse().unwrap();
        let project = Project::new(ProjectParts {
            sources: Sources::new(file.clone(), [(file, vec![])]).unwrap(),
            model,
            imports: Default::default(),
            metadata: Default::default(),
        })
        .unwrap();
        let bytes = save_project_bytes(&project).unwrap().bytes;
        let back = open_project_bytes(&bytes).unwrap();
        assert!(back.report.is_clean());
        let reopened = back.project.model();
        assert_eq!(reopened.parts(), project.model().parts());
        assert!(reopened.requirements().eq(project.model().requirements()));
        let name = input.parse().unwrap();
        let edited = reopened
            .with_parameter(&name, size.clone())
            .unwrap()
            .rebuild()
            .unwrap();
        assert_eq!(
            edited.model().parameters().value(&name).unwrap(),
            reopened.parameters().value_of(&size).unwrap()
        );
        assert!(
            edited
                .model()
                .requirements()
                .all(|(_, s)| *s == Status::Measured)
        );
    }
}
