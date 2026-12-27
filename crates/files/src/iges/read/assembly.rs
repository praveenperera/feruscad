//! Occurrence ownership and placement before shell reconstruction
use super::topology::Shells;
use super::*;

#[derive(Clone, Copy)]
struct Member {
    id: usize,
    matrix: usize,
}

#[derive(Default)]
struct Assembly {
    children: HashMap<usize, Vec<Member>>,
    roots: Vec<Member>,
}

#[derive(Clone)]
pub(super) struct Context {
    pub map: IgesPlacement,
    pub name: String,
    pub color: Option<Color>,
    pub groups: Vec<usize>,
}

impl Assembly {
    fn parse(file: &File, world: IgesPlacement, report: &mut IgesReadReport) -> Result<Self> {
        let mut graph = Self::default();
        let mut owned = HashSet::new();
        for e in &file.entries {
            file.current.set(e.id);
            if e.kind == 124 && e.matrix != 0 {
                file.place(e, world)?;
            }
            let (first, n) = match e.kind {
                408 | 430 => (1, 1),
                308 => (4, e.count(3)?),
                184 => (2, e.count(1)?),
                _ if e.is_group() => (2, e.count(1)?),
                _ => continue,
            };
            file.spend(n)?;
            let mut members = Vec::with_capacity(n);
            for i in first..first + n {
                let id = e.n(i)?;
                let member = file.lookup(id).map_err(|_| e.syntax())?;
                if e.kind == 408 && member.kind != 308 {
                    return Err(e.syntax());
                }
                let matrix = if e.kind == 184 { e.n(i + n)? } else { 0 };
                owned.insert(id);
                members.push(Member { id, matrix });
            }
            if e.is_group() || e.kind == 184 {
                let name = file.name(e, first + n + if e.kind == 184 { n } else { 0 })?;
                if !name.is_empty() {
                    report.group_names.insert(e.id, name);
                }
            }
            graph.children.insert(e.id, members);
        }
        let mut done = HashSet::new();
        for e in &file.entries {
            graph.check(e.id, &mut Vec::new(), &mut done)?;
            if e.is_occurrence() && !owned.contains(&e.id) {
                graph.roots.push(Member {
                    id: e.id,
                    matrix: 0,
                });
            }
        }
        Ok(graph)
    }

    // a cycle can be disconnected from all top-level occurrences
    fn check(&self, id: usize, path: &mut Vec<usize>, done: &mut HashSet<usize>) -> Result<()> {
        let Some(members) = self.children.get(&id) else {
            return Ok(());
        };
        if done.contains(&id) {
            return Ok(());
        }
        if path.contains(&id) {
            return Err(IgesReadError::Cycle);
        }
        if path.len() >= 64 {
            return Err(Limit);
        }
        path.push(id);
        for member in members {
            self.check(member.id, path, done)?
        }
        path.pop();
        done.insert(id);
        Ok(())
    }
}

impl IgesModel {
    pub(super) fn expand(&mut self, file: &File, world: IgesPlacement) -> Result<()> {
        let graph = Assembly::parse(file, world, &mut self.report)?;
        let root = Context {
            map: world,
            name: String::new(),
            color: None,
            groups: Vec::new(),
        };
        let mut shells = Shells::default();
        self.group(file, &graph, &graph.roots, &root, &mut shells, 0)?;
        shells.resolve(file, self)?;
        let imported: HashSet<_> = self
            .bodies
            .iter()
            .flat_map(|b| b.groups.iter().copied())
            .collect();
        for e in &file.entries {
            if self.report.group_names.contains_key(&e.id) && !imported.contains(&e.id) {
                self.loss(file, e.id, e.id, IgesIssue::GroupName)?;
            }
            if e.used.get() {
                continue;
            }
            let issue = match e.kind {
                _ if e.blanked => IgesIssue::Blanked,
                _ if e.is_occurrence() || e.kind == 308 => IgesIssue::Definition,
                124 | 314 => continue,
                406 if e.form == 15 => continue,
                // dependent geometry belongs to its owner even if conversion stopped early
                _ if e.subordinate => continue,
                514 | 510 => IgesIssue::Shell,
                _ => IgesIssue::NonSolid,
            };
            self.loss(file, e.id, e.id, issue)?;
        }
        Ok(())
    }

    fn group(
        &mut self,
        file: &File,
        graph: &Assembly,
        members: &[Member],
        parent: &Context,
        shells: &mut Shells,
        depth: usize,
    ) -> Result<()> {
        if depth > 64 {
            return Err(Limit);
        }
        let mut patches = Vec::new();
        for &Member { id, matrix } in members {
            if depth == 0 {
                file.occurrence.set(Some(id));
            }
            let e = file.get(id)?;
            if e.blanked {
                self.loss(file, id, id, IgesIssue::Blanked)?;
                if matches!(e.kind, 143 | 144) || e.is_group() {
                    shells.failed = true;
                }
                continue;
            }
            if matches!(e.kind, 143 | 144) {
                patches.push(id);
                continue;
            }
            let result = (|| {
                let map = file.matrix(id, matrix, parent.map)?;
                if e.kind == 186 {
                    self.bodies.push(file.msbo(e, map, parent)?);
                    return Ok(());
                }
                let Some(children) = graph.children.get(&id) else {
                    return self.loss(file, id, id, IgesIssue::NonSolid);
                };
                let mut context = parent.clone();
                context.map = file.place(e, map)?;
                context.color = e.color.or(parent.color);
                match e.kind {
                    408 | 430 => {
                        let mut name = file.name(e, if e.kind == 408 { 6 } else { 2 })?;
                        if e.kind == 408 {
                            let def = file.expect(children[0].id, 308)?;
                            if name.is_empty() {
                                name = def.field(2)?.to_owned()
                            }
                            let scale = match e.data.get(5).map(String::as_str) {
                                None | Some("") => 1.,
                                _ => e.real(5)?,
                            };
                            if scale <= 0. {
                                return Err(e.syntax());
                            }
                            context.map = context.map.then(IgesPlacement::scaled(scale, e.xyz(2)?));
                        }
                        if !name.is_empty() {
                            context.name = name;
                        }
                    }
                    308 => (),
                    _ => {
                        context.groups.push(id);
                        if let Some(name) = self.report.group_names.get(&id) {
                            context.name.clone_from(name);
                        }
                    }
                }
                if e.is_group() {
                    self.group(file, graph, children, &context, shells, depth + 1)
                } else {
                    let mut instance = Shells::default();
                    self.group(file, graph, children, &context, &mut instance, depth + 1)?;
                    instance.resolve(file, self)
                }
            })();
            match result {
                Err(Rejected(bad, issue)) => {
                    if e.is_group() {
                        shells.failed = true
                    }
                    self.loss(file, id, bad, issue)?
                }
                other => other?,
            }
        }
        if let Some(&root) = patches.first() {
            if depth == 0 {
                file.occurrence.set(Some(root));
            }
            if let Err(err) = file.patches(&patches, parent, shells) {
                let Rejected(bad, issue) = err else {
                    return Err(err);
                };
                shells.failed = true;
                self.loss(file, root, bad, issue)?;
            }
        }
        Ok(())
    }
}
