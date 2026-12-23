use super::mark::{self, Act, Said, Words};
use crate::write::letters;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

/// A part of a Word document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// The text itself.
    Document,
    /// A header.
    Header,
    /// A footer.
    Footer,
    /// The notes at the foot of the pages.
    Footnotes,
    /// The notes at the end.
    Endnotes,
}

impl fmt::Display for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Document => "document",
            Self::Header => "header",
            Self::Footer => "footer",
            Self::Footnotes => "footnotes",
            Self::Endnotes => "endnotes",
        })
    }
}

/// Where something stands in a template, counted from 1 as people do.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// A paragraph outside tables. What is in a text box stands where the box does.
    Paragraph {
        /// In which part.
        part: Part,
        /// Which of its paragraphs.
        number: u32,
    },
    /// A cell of a table in Word.
    Table {
        /// In which part.
        part: Part,
        /// Which of its tables.
        table: u32,
        /// Row of the table.
        row: u32,
        /// Cell of the row.
        column: u32,
    },
    /// A cell of a sheet.
    Cell {
        /// Name of the sheet.
        sheet: String,
        /// Row, from 1.
        row: u32,
        /// Column, from 0 as everywhere.
        column: usize,
    },
    /// The header or footer a sheet has on paper.
    Margin {
        /// Name of the sheet.
        sheet: String,
    },
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Paragraph { part, number } => write!(f, "{part}, paragraph {number}"),
            Self::Table {
                part,
                table,
                row,
                column,
            } => write!(f, "{part}, table {table}, row {row}, cell {column}"),
            Self::Cell { sheet, row, column } => write!(f, "{sheet}!{}{row}", letters(*column)),
            Self::Margin { sheet } => write!(f, "{sheet}, header or footer"),
        }
    }
}

/// What is wrong with a mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fault {
    /// `{{` without `}}`, or a mark that is none.
    Unfinished,
    /// The beginning of a section without its end.
    NotClosed,
    /// The end of a section without its beginning.
    NotOpened,
    /// Between its two marks there is nothing whole to repeat or keep.
    Crossed,
    /// Sections in sections more than 32 deep.
    TooDeep,
    /// A mark that cannot stand there.
    Misplaced,
    /// Changes nobody accepted yet.
    Revision,
    /// A comment.
    Comment,
    /// No such field.
    Unknown,
    /// A field of a list, outside the section that repeats it.
    Outside,
    /// The field holds something else than the mark is for.
    WrongSort,
    /// A formula names a place in rows that are repeated, and which of them it means cannot be known.
    Unclear,
}

impl Fault {
    /// Its name in small letters.
    pub fn code(self) -> &'static str {
        match self {
            Self::Unfinished => "unfinished",
            Self::NotClosed => "not_closed",
            Self::NotOpened => "not_opened",
            Self::Crossed => "crossed",
            Self::TooDeep => "too_deep",
            Self::Misplaced => "misplaced",
            Self::Revision => "revision",
            Self::Comment => "comment",
            Self::Unknown => "unknown",
            Self::Outside => "outside",
            Self::WrongSort => "wrong_sort",
            Self::Unclear => "unclear",
        }
    }
}

/// Something wrong with a template, for those who wrote it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Problem {
    /// What is wrong.
    pub fault: Fault,
    /// The mark as it stands there, or the place a formula names; empty where it is about neither.
    pub mark: String,
    /// Where it stands.
    pub place: Place,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {} in {}", self.fault.code(), self.mark, self.place)
    }
}

/// What a field holds, to compare the marks of a template with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Field {
    /// A text.
    Text,
    /// A text with a value behind it.
    Value,
    /// A picture.
    Picture,
    /// Fields of its own.
    Record(Fields),
    /// Rows with these fields.
    List(Fields),
}

/// What a template asks for: a field that a mark names.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Asked {
    /// Its name as the mark has it, without `.number`: `customer.city`.
    pub name: String,
    /// What it is to be.
    pub sort: Sort,
    /// The lists that are repeated around the mark, the outermost first. The field may be one of theirs, or of the record.
    pub within: Vec<String>,
}

/// What a mark wants of its field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Sort {
    /// Only whether there is anything in it.
    Flag,
    /// Its text.
    Text,
    /// Its value, or its text and its value.
    Value,
    /// A picture.
    Picture,
    /// Rows.
    List,
}

/// The fields there are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fields(BTreeMap<String, Field>);

impl Fields {
    /// None yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// With one more, or another of that name.
    #[must_use]
    pub fn with(mut self, name: impl Into<String>, field: Field) -> Self {
        self.0.insert(name.into(), field);
        self
    }

    fn get(&self, name: &str) -> Option<&Field> {
        self.0.get(name)
    }

    /// The names of the fields of its lists, however deep.
    fn listed(&self) -> HashSet<&str> {
        let mut all = HashSet::new();
        let mut waiting = vec![(self, false)];
        while let Some((fields, list)) = waiting.pop() {
            for (name, field) in &fields.0 {
                if list {
                    all.insert(name.as_str());
                }
                match field {
                    Field::List(inner) => waiting.push((inner, true)),
                    Field::Record(inner) => waiting.push((inner, false)),
                    Field::Text | Field::Value | Field::Picture => {}
                }
            }
        }
        all
    }
}

/// A mark that is one.
#[derive(Clone, Debug)]
pub(crate) struct Mark {
    pub act: Act,
    pub path: Vec<String>,
    /// The text a field has to have, for what stands there only then.
    pub is: Option<String>,
    shown: String,
    place: Place,
    /// The section it is in.
    up: Option<u32>,
    node: Option<u32>,
    /// Alone in a cell of a sheet: the only place for a value itself.
    pub alone: bool,
}

const DEEPEST: usize = 32;

/// All marks of a template, by their numbers.
#[derive(Clone, Debug, Default)]
pub(crate) struct Marks {
    pub words: Words,
    pub all: Vec<Mark>,
    pub problems: Vec<Problem>,
    /// By each problem, the number of the mark it is about or stands before.
    at: Vec<u32>,
    /// The problems again, while they are gathered.
    known: HashSet<Problem>,
    /// Those with nothing but space between them and the next in the same text.
    touching: HashSet<u32>,
    /// Bytes what the cells of a file share may still take when each gets its own, and whether that was not enough.
    pub left: usize,
    pub full: bool,
}

impl Marks {
    /// None yet.
    pub fn new(options: &super::TemplateOptions) -> Self {
        Self {
            words: options.words.clone(),
            left: usize::try_from(options.unpacked).unwrap_or(usize::MAX),
            ..Self::default()
        }
    }

    /// Takes the marks of a text, which are at these places in it; gives the numbers of those that are marks.
    pub fn take(
        &mut self,
        text: &str,
        place: &dyn Fn() -> Place,
    ) -> Vec<(std::ops::Range<usize>, u32)> {
        let mut all: Vec<(std::ops::Range<usize>, u32)> = Vec::new();
        for spot in mark::find(text, &self.words) {
            let shown = text.get(spot.at.clone()).unwrap_or_default();
            let Some(id) = self.add(spot.said, shown, place()) else {
                continue;
            };
            if let Some((before, last)) = all.last()
                && text
                    .get(before.end..spot.at.start)
                    .is_some_and(|t| t.trim().is_empty())
            {
                self.touching.insert(*last);
            }
            all.push((spot.at, id));
        }
        all
    }

    /// Its number; none where it is a problem.
    fn add(&mut self, said: Option<Said>, shown: &str, place: Place) -> Option<u32> {
        let Some(said) = said else {
            self.problem(Fault::Unfinished, shown, place);
            return None;
        };
        self.all.push(Mark {
            act: said.act,
            path: said.path,
            is: said.is,
            shown: shown.to_owned(),
            place,
            up: None,
            node: None,
            alone: false,
        });
        Some(self.all.len() as u32 - 1)
    }

    pub fn problem(&mut self, fault: Fault, mark: &str, place: Place) {
        self.problem_at(self.all.len() as u32, fault, mark, place);
    }

    fn problem_at(&mut self, at: u32, fault: Fault, mark: &str, place: Place) {
        let problem = Problem {
            fault,
            mark: mark.to_owned(),
            place,
        };
        // Word keeps text boxes twice, and a change in every run it touched.
        if self.known.insert(problem.clone()) {
            self.problems.push(problem);
            self.at.push(at);
        }
    }

    /// Puts the problems in the order in which they stand in the file.
    pub fn in_order(&mut self) {
        self.known = HashSet::new();
        let at = std::mem::take(&mut self.at);
        let mut all: Vec<_> = at
            .into_iter()
            .zip(std::mem::take(&mut self.problems))
            .collect();
        all.sort_by_key(|(at, _)| *at);
        self.problems = all.into_iter().map(|(_, problem)| problem).collect();
    }

    pub fn wrong(&mut self, fault: Fault, number: u32) {
        if let Some(mark) = self.get(number).cloned() {
            self.problem_at(number, fault, &mark.shown, mark.place);
        }
    }

    pub fn get(&self, mark: u32) -> Option<&Mark> {
        self.all.get(mark as usize)
    }

    pub fn shown(&self, mark: u32) -> String {
        self.get(mark).map_or_else(String::new, |m| m.shown.clone())
    }

    pub fn act(&self, mark: u32) -> Option<Act> {
        self.get(mark).map(|m| m.act)
    }

    pub fn node(&self, mark: u32) -> Option<u32> {
        self.get(mark).and_then(|m| m.node)
    }

    pub fn set_node(&mut self, mark: u32, node: u32) {
        if let Some(mark) = self.all.get_mut(mark as usize) {
            mark.node = Some(node);
        }
    }

    pub fn set_alone(&mut self, mark: u32) {
        if let Some(mark) = self.all.get_mut(mark as usize) {
            mark.alone = true;
        }
    }

    /// Finds the two marks of every section among those from `first` on, inner sections first. What is deeper than may be is a problem and no
    /// section: everything that goes through sections calls itself for each level.
    pub fn pair(&mut self, first: usize) -> Vec<(u32, u32)> {
        let mut pairs = Vec::new();
        let mut faults = Vec::new();
        let mut ups = Vec::with_capacity(self.all.len().saturating_sub(first));
        // The sections that are open, and where in there those of each name are.
        let mut open: Vec<(u32, &[String])> = Vec::new();
        let mut named: HashMap<&[String], Vec<usize>> = HashMap::new();
        for (n, mark) in (0..).zip(&self.all).skip(first) {
            let around = open.get(..DEEPEST).unwrap_or(&open);
            ups.push(around.last().map(|(o, _)| *o));
            let path = mark.path.as_slice();
            if mark.act.opens() {
                named.entry(path).or_default().push(open.len());
                open.push((n, path));
                if open.len() == DEEPEST + 1 {
                    faults.push((Fault::TooDeep, n));
                }
            } else if mark.act == Act::End {
                let Some(at) = named.get(path).and_then(|all| all.last()).copied() else {
                    faults.push((Fault::NotOpened, n));
                    continue;
                };
                for (deep, (from, name)) in (at..).zip(open.split_off(at)) {
                    named.get_mut(name).map(Vec::pop);
                    if deep > at {
                        faults.push((Fault::NotClosed, from));
                    } else if from + 1 == n
                        && self.touching.contains(&from)
                        && self.act(from) == Some(Act::Each)
                    {
                        // Whoever writes this means the row it stands in.
                        faults.push((Fault::Crossed, from));
                    } else if deep < DEEPEST {
                        pairs.push((from, n));
                    }
                }
            }
        }
        faults.extend(open.iter().map(|(lost, _)| (Fault::NotClosed, *lost)));
        for (mark, up) in self.all.iter_mut().skip(first).zip(ups) {
            mark.up = up;
        }
        for (fault, n) in faults {
            self.wrong(fault, n);
        }
        pairs
    }

    /// The fields that are asked for, each once, in order.
    pub fn asked(&self) -> Vec<Asked> {
        let mut all: Vec<(Asked, usize)> = Vec::new();
        let mut lists: HashMap<Vec<String>, usize> = HashMap::new();
        let mut around: HashMap<Option<u32>, usize> = HashMap::new();
        let mut known: HashMap<(usize, String), Vec<usize>> = HashMap::new();
        for mark in &self.all {
            let mut path = mark.path.as_slice();
            let sort = match mark.act {
                Act::End => continue,
                // To be held against a text, it has to be one.
                Act::If | Act::Unless if mark.is.is_some() => Sort::Text,
                Act::If | Act::Unless => Sort::Flag,
                Act::Each => Sort::List,
                Act::Picture(_) => Sort::Picture,
                Act::Text => match path.split_last() {
                    Some((last, rest)) if *last == self.words.number && !rest.is_empty() => {
                        path = rest;
                        Sort::Value
                    }
                    _ => Sort::Text,
                },
            };
            // The marks of a section are all in the same lists.
            let lists = match around.get(&mark.up) {
                Some(n) => *n,
                None => {
                    let within = self.lists(mark.up);
                    let next = lists.len();
                    let n = *lists.entry(within).or_insert(next);
                    around.insert(mark.up, n);
                    n
                }
            };
            let name = path.join(".");
            let same = |n: &&usize| {
                // A text is also what a value has, and whether there is anything can be said of all.
                all.get(**n).is_some_and(|a: &(Asked, usize)| {
                    let (least, most) = (a.0.sort.min(sort), a.0.sort.max(sort));
                    least == Sort::Flag || most <= Sort::Value || a.0.sort == sort
                })
            };
            let known = known.entry((lists, name.clone())).or_default();
            if let Some(n) = known.iter().find(same).copied() {
                if let Some((asked, _)) = all.get_mut(n) {
                    asked.sort = asked.sort.max(sort);
                }
                continue;
            }
            known.push(all.len());
            let within = Vec::new();
            all.push((Asked { name, sort, within }, lists));
        }
        let mut names = vec![Vec::new(); lists.len()];
        for (within, n) in lists {
            if let Some(to) = names.get_mut(n) {
                *to = within;
            }
        }
        all.into_iter()
            .map(|(asked, lists)| Asked {
                within: names.get(lists).cloned().unwrap_or_default(),
                ..asked
            })
            .collect()
    }

    /// The names of the lists around a section and its own, the outermost first.
    fn lists(&self, section: Option<u32>) -> Vec<String> {
        let mut all = Vec::new();
        let mut up = section;
        while let Some(around) = up.and_then(|n| self.get(n)) {
            if around.act == Act::Each {
                all.push(around.path.join("."));
            }
            up = around.up;
        }
        all.reverse();
        all
    }

    /// What is wrong with the marks if these are the fields.
    pub fn check(&self, fields: &Fields) -> Vec<Problem> {
        let mut problems = Vec::new();
        let listed = fields.listed();
        let mut lists: Vec<Option<&Fields>> = vec![None; self.all.len()];
        for (n, mark) in self.all.iter().enumerate() {
            if mark.act == Act::End {
                continue;
            }
            // The lists around it, from the inside out.
            let mut around = Vec::new();
            let mut up = mark.up;
            while let Some(at) = up {
                around.extend(lists.get(at as usize).copied().flatten());
                up = self.get(at).and_then(|m| m.up);
            }
            match self.sort(mark, fields, &listed, &around) {
                Ok(list) => {
                    if let Some(to) = lists.get_mut(n) {
                        *to = list;
                    }
                }
                Err(fault) => problems.push(Problem {
                    fault,
                    mark: mark.shown.clone(),
                    place: mark.place.clone(),
                }),
            }
        }
        problems
    }

    /// For a mark that repeats a list, its fields.
    fn sort<'f>(
        &self,
        mark: &Mark,
        fields: &'f Fields,
        listed: &HashSet<&str>,
        around: &[&'f Fields],
    ) -> Result<Option<&'f Fields>, Fault> {
        let missing = |name: &str| {
            if listed.contains(name) {
                Fault::Outside
            } else {
                Fault::Unknown
            }
        };
        let (first, rest) = mark.path.split_first().ok_or(Fault::Unknown)?;
        let mut field = around
            .iter()
            .find_map(|f| f.get(first))
            .or_else(|| fields.get(first))
            .ok_or_else(|| missing(first))?;
        let mut value = false;
        for (n, step) in rest.iter().enumerate() {
            let last = n + 1 == rest.len();
            field = match field {
                Field::Record(inner) => inner.get(step).ok_or(Fault::Unknown)?,
                Field::List(inner) => {
                    let found = inner.get(step).ok_or(Fault::Unknown)?;
                    if !around.iter().any(|f| std::ptr::eq(*f, inner)) {
                        return Err(Fault::Outside);
                    }
                    found
                }
                Field::Value if last && *step == self.words.number => {
                    value = true;
                    field
                }
                Field::Text | Field::Picture if last && *step == self.words.number => {
                    return Err(Fault::WrongSort);
                }
                Field::Text | Field::Value | Field::Picture => return Err(Fault::Unknown),
            };
        }
        let fits = match (mark.act, field) {
            (Act::Each, Field::List(inner)) => return Ok(Some(inner)),
            (Act::Text, Field::Text | Field::Value) | (Act::Picture(_), Field::Picture) => true,
            (Act::If | Act::Unless, Field::List(_) | Field::Record(_) | Field::Picture) => {
                mark.is.is_none()
            }
            (Act::If | Act::Unless | Act::End, _) => true,
            (Act::Each | Act::Text | Act::Picture(_), _) => false,
        };
        if !fits {
            return Err(Fault::WrongSort);
        }
        if value && mark.act == Act::Text && !mark.alone {
            return Err(Fault::Misplaced);
        }
        Ok(None)
    }
}
