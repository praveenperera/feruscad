use super::{Check, Formula, Key, Kind, Lower, Node, Scope, Site};
use feruscad_files::parametric::{Drive, MotionCheck, MotionStock, MotionTest, Travel};
use std::collections::BTreeMap;

impl Node {
    pub(super) fn around(&self) -> Option<Travel> {
        if self.call() == "axis" {
            Some(Travel::Around(
                self.arg(0)?.coords()?,
                self.arg(1)?.direction()?,
            ))
        } else {
            Some(Travel::Around(
                std::array::from_fn(|_| Formula::mm(0.)),
                self.direction()?,
            ))
        }
    }
    fn movement(&self) -> Option<(Travel, Formula)> {
        let arg = self.arg(0)?;
        let way = match self.call() {
            "turn_around" | "pushed_turn" => arg.around()?,
            "slide_along" | "pushed_slide" => Travel::Along(arg.direction()?),
            _ => return None,
        };
        let rate = match self.arg(1) {
            Some(f) => f.scalar()?,
            None => Formula::number(1.),
        };
        Some((way, rate))
    }
    pub(super) fn filament(&self) -> Option<feruscad_files::parametric::PlannedFilament> {
        let Kind::Text(name) = &self.arg(1)?.kind else {
            return None;
        };
        let color = self.arg(2)?;
        if self.call() != "filament" || self.extra(3) || color.call() != "rgb" || color.extra(3) {
            return None;
        }
        let channel = |i| color.arg(i)?.integer()?.try_into().ok();
        Some(feruscad_files::parametric::PlannedFilament {
            slot: self.arg(0)?.integer()?.try_into().ok()?,
            name: name.clone(),
            rgb: [channel(0)?, channel(1)?, channel(2)?],
        })
    }
}

impl Lower<'_> {
    pub(super) fn motion_requirement(
        &self,
        item: &Node,
        captured: &BTreeMap<Site, Key>,
    ) -> Option<Check> {
        let target = |n: &Node| self.target(n, captured);
        let names = |node: Option<&Node>| {
            node.map_or(Some(&[][..]), Node::items)?
                .iter()
                .map(|p| target(p))
                .collect::<Option<Vec<_>>>()
        };
        if item.call() == "stops_at" && !item.extra(7) {
            if !matches!(self.scope, Scope::Design)
                || self
                    .notes
                    .iter()
                    .any(|(_, n)| n.what == super::IntentKind::Features)
            {
                return None;
            }
            let mut moving = vec![target(item.arg(0)?)?];
            moving.extend(names(item.arg(4))?);
            let without = names(item.arg(5))?;
            let obstacles = self
                .parts
                .occurrences
                .iter()
                .map(|o| &o.name)
                .filter(|n| !moving.contains(n) && !without.contains(n))
                .cloned()
                .collect();
            let way = match (item.arg(2), item.arg(3)) {
                (Some(d), None) => Travel::Along(d.direction()?),
                (None, Some(a)) => a.around()?,
                _ => return None,
            };
            return Some(Check::Motion(Box::new(MotionCheck::StopsAt {
                moving,
                obstacles,
                way,
                limit: item.arg(1)?.scalar()?,
                deeper_than: item.optional_length(6)?,
            })));
        }
        let test = match item.call() {
            "keeps_clear" if !item.extra(2) => MotionTest::KeepsClear(item.arg(1)?.length()?),
            "stays_down" if !item.extra(4) => {
                let ways = item
                    .arg(2)?
                    .items()?
                    .iter()
                    .map(|w| {
                        if w.call() != "way_up" {
                            return None;
                        }
                        let Kind::Text(name) = &w.arg(0)?.kind else {
                            return None;
                        };
                        Some((name.clone(), w.arg(1)?.direction()?))
                    })
                    .collect::<Option<_>>()?;
                MotionTest::StaysDown {
                    held: names(item.arg(1))?,
                    ways,
                    climb: item.arg(3)?.length()?,
                }
            }
            _ => return None,
        };
        let mut chain = item.arg(0)?;
        let mut tracks = vec![];
        let mut touching = vec![];
        while chain.call() != "motion" && chain.call() != "turn_motion" {
            let first = chain.arg(1)?;
            match chain.call() {
                "with_part" | "with_fixed" | "with_moving" if !chain.extra(3) => {
                    let stock = if first.call() == "not_in_design" {
                        let solid = first.arg(1)?;
                        if solid.call() != "cylinder_along" || solid.extra(3) {
                            return None;
                        }
                        MotionStock::Cylinder {
                            name: first.arg(0)?.text_part_key()?.1,
                            ends: Box::new([solid.arg(1)?.coords()?, solid.arg(2)?.coords()?]),
                            radius: solid.arg(0)?.length()?,
                        }
                    } else {
                        MotionStock::Placed(target(first)?)
                    };
                    let moves = chain
                        .arg(2)
                        .map_or(Some(&[][..]), Node::items)?
                        .iter()
                        .map(|m| m.movement())
                        .collect::<Option<_>>()?;
                    tracks.push((stock, moves));
                }
                "with_touching" if !chain.extra(4) => {
                    let depth = match chain.arg(3) {
                        Some(d) => d.length()?,
                        None => Formula::mm(0.),
                    };
                    touching.push(([target(first)?, target(chain.arg(2)?)?], depth));
                }
                _ => return None,
            }
            chain = chain.arg(0)?;
        }
        tracks.reverse();
        touching.reverse();
        let drive = if chain.call() == "turn_motion" {
            Drive::Turn
        } else {
            Drive::Slide
        };
        let range = [chain.arg(0)?.scalar()?, chain.arg(1)?.scalar()?];
        Some(Check::Motion(Box::new(MotionCheck::Sweep {
            drive,
            range,
            tracks,
            touching,
            test,
        })))
    }
}
