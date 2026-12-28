//! Occurrence ownership and placement before shell reconstruction
use super::topology::Shells;
use super::*;
use std::cmp::Reverse;

#[derive(Clone, Copy)]
struct Member {
    id: usize,
    matrix: usize,
}

#[derive(Default)]
struct Assembly {
    children: HashMap<usize, Vec<Member>>,
    roots: Vec<Member>,
    selections: HashMap<(usize, usize), Vec<usize>>,
    bases: HashSet<usize>,
}

#[derive(Clone)]
pub(super) struct Context {
    pub map: IgesPlacement,
    instance: Option<String>,
    fallback: String,
    pub color: Option<Color>,
    pub groups: Vec<IgesEntity>,
}

impl Context {
    pub(super) fn name(&self, definition: String) -> String {
        if let Some(instance) = &self.instance {
            instance.clone()
        } else if definition.is_empty() {
            self.fallback.clone()
        } else {
            definition
        }
    }
}

impl Assembly {
    fn parse(file: &File, world: IgesPlacement, report: &mut IgesReadReport) -> Result<Self> {
        let mut graph = Self::default();
        let mut owned = HashSet::new();
        let mut selections = Vec::new();
        let mut parents = HashMap::new();
        for e in &file.entries {
            file.current.set(e.id);
            if e.kind == 124 {
                match file.matrix(e.id, e.id, world) {
                    Ok(_) => (),
                    Err(Rejected(_, issue)) => report.losses.push(IgesLoss {
                        occurrence: report.losses.len(),
                        root: IgesEntity(e.id),
                        entity: IgesEntity(e.id),
                        kind: IgesKind(e.kind),
                        issue,
                    }),
                    Err(err) => return Err(err),
                }
            }
            let (first, n) = match e.kind {
                143 | 144 | 510 => {
                    graph.bases.insert(e.n(if e.kind == 143 { 2 } else { 1 })?);
                    continue;
                }
                408 | 430 => (1, 1),
                308 => (4, e.count(3)?),
                184 => (2, e.count(1)?),
                _ if e.is_group() => (2, e.count(1)?),
                _ => continue,
            };
            file.spend(n)?;
            let mut members = Vec::with_capacity(n);
            let group = e.is_group() && e.matrix == 0 && !e.blanked;
            let mut faces = 0;
            for i in first..first + n {
                let id = e.n(i)?;
                if id == 0 && e.is_group() {
                    continue;
                }
                let member = file.lookup(id).map_err(|_| e.syntax())?;
                if e.kind == 408 && member.kind != 308 {
                    return Err(e.syntax());
                }
                let matrix = if e.kind == 184 { e.n(i + n)? } else { 0 };
                if member.is_group() {
                    parents
                        .entry(id)
                        .or_insert_with(Vec::new)
                        .push((e.id, matrix));
                }
                if matches!(member.kind, 143 | 144) {
                    faces += 1;
                }
                owned.insert(id);
                members.push(Member { id, matrix });
            }
            if group {
                selections.push((Reverse(faces), e.form == 7, e.id));
            }
            if e.is_group() || e.kind == 184 {
                let name = file.name(e, first + n + if e.kind == 184 { n } else { 0 })?;
                if !name.is_empty() {
                    report.group_names.insert(IgesEntity(e.id), name);
                }
            }
            graph.children.insert(e.id, members);
        }
        // only sibling groups with the same placements share ownership.
        // a selection can name a subset of a shell in a larger group
        selections.sort_unstable();
        let mut scopes = HashMap::new();
        let mut owners = HashMap::new();
        for (_, _, group) in selections {
            let scope = *scopes
                .entry(parents.remove(&group).unwrap_or_default())
                .or_insert(group);
            let members = graph.children.get_mut(&group).ok_or(SYNTAX)?;
            members.retain(|m| {
                if !matches!(file.entries[m.id / 2].kind, 143 | 144 | 186) {
                    return true;
                }
                let owner = *owners.entry((scope, m.id)).or_insert(group);
                if owner == group {
                    return true;
                }
                graph
                    .selections
                    .entry((owner, m.id))
                    .or_default()
                    .push(group);
                false
            });
        }
        let mut done = HashSet::new();
        for e in &file.entries {
            graph.check(e.id, &mut Vec::new(), &mut done)?;
            let bare = e.is_surface() && !graph.bases.contains(&e.id) && !e.subordinate;
            if (e.is_occurrence() || bare) && !owned.contains(&e.id) {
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
            instance: None,
            fallback: String::new(),
            color: None,
            groups: Vec::new(),
        };
        let mut shells = Shells::default();
        self.group(file, &graph, &graph.roots, &root, &mut shells, 0)?;
        shells.resolve(file, self)?;
        if !graph.selections.is_empty() {
            for body in &mut self.bodies {
                let Some(&owner) = body.groups.last() else {
                    continue;
                };
                let mut groups: HashSet<_> = body.groups.iter().copied().collect();
                let faces = body.face_colors.iter().map(|source| source.face.0);
                for id in std::iter::once(body.entity.0).chain(faces) {
                    if let Some(additional) = graph.selections.get(&(owner.0, id)) {
                        file.current.set(id);
                        file.spend(additional.len())?;
                        body.groups.extend(
                            additional
                                .iter()
                                .copied()
                                .map(IgesEntity)
                                .filter(|id| groups.insert(*id)),
                        );
                    }
                }
            }
        }
        let imported: HashSet<_> = self
            .bodies
            .iter()
            .flat_map(|b| b.groups.iter().copied())
            .collect();
        for e in &file.entries {
            if self.report.group_names.contains_key(&IgesEntity(e.id))
                && !imported.contains(&IgesEntity(e.id))
            {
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
                continue;
            }
            if matches!(e.kind, 143 | 144) {
                patches.push(id);
                continue;
            }
            if e.is_surface() {
                if !graph.bases.contains(&id) {
                    shells.missing(&parent.groups, None);
                    self.loss(file, id, id, IgesIssue::Shell)?;
                }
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
                        let name = file.name(e, if e.kind == 408 { 6 } else { 2 })?;
                        if e.kind == 408 {
                            let def = file.expect(children[0].id, 308)?;
                            context.fallback = def.field(2)?.to_owned();
                            let scale = match e.data.get(5).map(String::as_str) {
                                None | Some("") => 1.,
                                _ => e.real(5)?,
                            };
                            if scale <= 0. {
                                return Err(Rejected(id, IgesIssue::Transform));
                            }
                            context.map = context.map.then(IgesPlacement::scaled(scale, e.xyz(2)?));
                        }
                        if !name.is_empty() {
                            context.instance = Some(name);
                        }
                    }
                    308 => (),
                    _ => {
                        context.groups.push(IgesEntity(id));
                        if let Some(name) = self.report.group_names.get(&IgesEntity(id)) {
                            context.fallback.clone_from(name);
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
                // each visit can place the same solid, even under the same nested instance
                Err(Rejected(bad, issue)) => self.loss(file, id, bad, issue)?,
                other => other?,
            }
        }
        if let Some(&root) = patches.first() {
            if depth == 0 {
                file.occurrence.set(Some(root));
            }
            file.patches(&patches, parent, shells, self)?;
        }
        Ok(())
    }
}
