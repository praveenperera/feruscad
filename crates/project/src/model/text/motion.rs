use super::checks_extra::AssemblyText;
use super::shapes::{point, point_text};
use super::*;
use feruscad_files::parametric::{
    Drive, MotionCheck, MotionStock, MotionTest, PlannedMotionTrain, Travel,
};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TrainText {
    sun: usize,
    planet: usize,
    planets: usize,
    module: FormulaText,
    thickness: FormulaText,
    rim: FormulaText,
    backlash: FormulaText,
    sun_bore: Option<FormulaText>,
    planet_bore: Option<FormulaText>,
    inner_feet: bool,
}
impl TrainText {
    pub(super) fn of(t: &PlannedMotionTrain) -> Written<Self> {
        Ok(Self {
            sun: t.sun,
            planet: t.planet,
            planets: t.planets,
            module: FormulaText::of(&t.module)?,
            thickness: FormulaText::of(&t.thickness)?,
            rim: FormulaText::of(&t.rim)?,
            backlash: FormulaText::of(&t.backlash)?,
            sun_bore: t.sun_bore.as_ref().map(FormulaText::of).transpose()?,
            planet_bore: t.planet_bore.as_ref().map(FormulaText::of).transpose()?,
            inner_feet: t.inner_feet,
        })
    }
    pub(super) fn train(self) -> Read<PlannedMotionTrain> {
        Ok(PlannedMotionTrain {
            sun: self.sun,
            planet: self.planet,
            planets: self.planets,
            module: self.module.formula()?,
            thickness: self.thickness.formula()?,
            rim: self.rim.formula()?,
            backlash: self.backlash.formula()?,
            sun_bore: self
                .sun_bore
                .as_ref()
                .map(FormulaText::formula)
                .transpose()?,
            planet_bore: self
                .planet_bore
                .as_ref()
                .map(FormulaText::formula)
                .transpose()?,
            inner_feet: self.inner_feet,
        })
    }
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum TravelText {
    Along(DirectionText),
    Around([FormulaText; 3], DirectionText),
}
impl TravelText {
    pub(super) fn of(t: &Travel) -> Written<Self> {
        Ok(match t {
            Travel::Along(d) => Self::Along(DirectionText::of(d)?),
            Travel::Around(p, d) => Self::Around(point_text(p)?, DirectionText::of(d)?),
        })
    }
    pub(super) fn travel(self) -> Read<Travel> {
        Ok(match self {
            Self::Along(d) => Travel::Along(d.direction()?),
            Self::Around(p, d) => Travel::Around(point(p)?, d.direction()?),
        })
    }
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum StockText {
    Placed(Name),
    Cylinder {
        name: Name,
        ends: [[FormulaText; 3]; 2],
        radius: FormulaText,
    },
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum TestText {
    KeepsClear(FormulaText),
    StaysDown {
        held: Vec<Name>,
        ways: Vec<(String, DirectionText)>,
        climb: FormulaText,
    },
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum MotionText {
    Sweep {
        drive: Drive,
        range: [FormulaText; 2],
        tracks: Vec<(StockText, Vec<(TravelText, FormulaText)>)>,
        touching: Vec<([Name; 2], FormulaText)>,
        test: TestText,
    },
    StopsAt {
        moving: Vec<Name>,
        obstacles: Vec<Name>,
        way: TravelText,
        limit: FormulaText,
    },
    GearGap {
        train: TrainText,
        limit: LimitWord,
        size: FormulaText,
    },
    Assembly(Box<AssemblyText>),
}
impl MotionText {
    pub(super) fn of(check: &MotionCheck) -> Written<Self> {
        let names = |v: &[Key]| v.iter().map(Name::from).collect();
        Ok(match check {
            MotionCheck::Sweep {
                drive,
                range,
                tracks,
                touching,
                test,
            } => Self::Sweep {
                drive: *drive,
                range: pair(range.each_ref(), FormulaText::of)?,
                tracks: each(tracks, |(stock, moves)| -> Written<_> {
                    let stock = match stock {
                        MotionStock::Placed(k) => StockText::Placed(k.into()),
                        MotionStock::Cylinder { name, ends, radius } => StockText::Cylinder {
                            name: name.into(),
                            ends: pair(ends.each_ref(), point_text)?,
                            radius: FormulaText::of(radius)?,
                        },
                    };
                    Ok((
                        stock,
                        each(moves, |(way, f)| -> Written<_> {
                            Ok((TravelText::of(way)?, FormulaText::of(f)?))
                        })?,
                    ))
                })?,
                touching: each(touching, |(keys, f)| -> Written<_> {
                    Ok((keys.each_ref().map(Name::from), FormulaText::of(f)?))
                })?,
                test: match test {
                    MotionTest::KeepsClear(f) => TestText::KeepsClear(FormulaText::of(f)?),
                    MotionTest::StaysDown { held, ways, climb } => TestText::StaysDown {
                        held: names(held),
                        ways: each(ways, |(n, d)| -> Written<_> {
                            Ok((n.clone(), DirectionText::of(d)?))
                        })?,
                        climb: FormulaText::of(climb)?,
                    },
                },
            },
            MotionCheck::StopsAt {
                moving,
                obstacles,
                way,
                limit,
            } => Self::StopsAt {
                moving: names(moving),
                obstacles: names(obstacles),
                way: TravelText::of(way)?,
                limit: FormulaText::of(limit)?,
            },
            MotionCheck::GearGap { train, limit, size } => Self::GearGap {
                train: TrainText::of(train)?,
                limit: (*limit).into(),
                size: FormulaText::of(size)?,
            },
            MotionCheck::Assembly(own) => Self::Assembly(Box::new(AssemblyText::of(own)?)),
        })
    }
    pub(super) fn check(self) -> Read<MotionCheck> {
        let names = |v: Vec<Name>| v.into_iter().map(|n| n.0).collect();
        Ok(match self {
            Self::Sweep {
                drive,
                range,
                tracks,
                touching,
                test,
            } => MotionCheck::Sweep {
                drive,
                range: pair(range, |f| f.formula())?,
                tracks: each(tracks, |(stock, moves)| -> Read<_> {
                    let stock = match stock {
                        StockText::Placed(k) => MotionStock::Placed(k.0),
                        StockText::Cylinder { name, ends, radius } => MotionStock::Cylinder {
                            name: name.0,
                            ends: Box::new(pair(ends, point)?),
                            radius: radius.formula()?,
                        },
                    };
                    Ok((
                        stock,
                        each(moves, |(way, f)| -> Read<_> {
                            Ok((way.travel()?, f.formula()?))
                        })?,
                    ))
                })?,
                touching: each(touching, |(keys, f)| -> Read<_> {
                    Ok((keys.map(|k| k.0), f.formula()?))
                })?,
                test: match test {
                    TestText::KeepsClear(f) => MotionTest::KeepsClear(f.formula()?),
                    TestText::StaysDown { held, ways, climb } => MotionTest::StaysDown {
                        held: names(held),
                        ways: each(ways, |(n, d)| -> Read<_> { Ok((n, d.direction()?)) })?,
                        climb: climb.formula()?,
                    },
                },
            },
            Self::StopsAt {
                moving,
                obstacles,
                way,
                limit,
            } => MotionCheck::StopsAt {
                moving: names(moving),
                obstacles: names(obstacles),
                way: way.travel()?,
                limit: limit.formula()?,
            },
            Self::GearGap { train, limit, size } => MotionCheck::GearGap {
                train: train.train()?,
                limit: limit.into(),
                size: size.formula()?,
            },
            Self::Assembly(own) => MotionCheck::Assembly(Box::new(own.check()?)),
        })
    }
}
