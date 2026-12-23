use super::mark::{Act, Said, Words};
use crate::write::letters;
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
        }
    }
}

/// Something wrong with a template, for those who wrote it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Problem {
    /// What is wrong.
    pub fault: Fault,
    /// The mark as it stands there; empty where it is not about one.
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
pub struct Fields(Vec<(String, Field)>);

impl Fields {
    /// None yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// With one more.
    #[must_use]
    pub fn with(mut self, name: impl Into<String>, field: Field) -> Self {
        self.0.push((name.into(), field));
        self
    }

    fn get(&self, name: &str) -> Option<&Field> {
        self.0.iter().find(|(n, _)| n == name).map(|(_, f)| f)
    }

    /// Whether some list has a field of this name.
    fn deep(&self, name: &str) -> bool {
        self.0.iter().any(|(_, field)| match field {
            Field::List(fields) => fields.get(name).is_some() || fields.deep(name),
            Field::Record(fields) => fields.deep(name),
            Field::Text | Field::Value | Field::Picture => false,
        })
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
    pub at: Vec<u32>,
}

impl Marks {
    /// Its number; none where it is a problem.
    pub fn add(&mut self, said: Option<Said>, shown: &str, place: Place) -> Option<u32> {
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
        if !self.problems.contains(&problem) {
            self.problems.push(problem);
            self.at.push(at);
        }
    }

    /// Puts the problems in the order in which they stand in the file.
    pub fn in_order(&mut self) {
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

    /// Finds the two marks of every section among those from `first` on, inner sections first.
    pub fn pair(&mut self, first: usize) -> Vec<(u32, u32)> {
        let mut pairs = Vec::new();
        let mut open: Vec<u32> = Vec::new();
        for n in first as u32..self.all.len() as u32 {
            let up = open.last().copied();
            let Some(mark) = self.all.get_mut(n as usize) else {
                continue;
            };
            mark.up = up;
            if mark.act.opens() {
                open.push(n);
                if open.len() == DEEPEST + 1 {
                    self.wrong(Fault::TooDeep, n);
                }
            } else if mark.act == Act::End {
                let path = mark.path.clone();
                let same = |o: &u32| self.get(*o).is_some_and(|m| m.path == path);
                let Some(at) = open.iter().rposition(same) else {
                    self.wrong(Fault::NotOpened, n);
                    continue;
                };
                for lost in open.split_off(at + 1) {
                    self.wrong(Fault::NotClosed, lost);
                }
                if let Some(from) = open.pop() {
                    pairs.push((from, n));
                }
            }
        }
        for lost in open {
            self.wrong(Fault::NotClosed, lost);
        }
        pairs
    }

    /// The fields that are asked for, each once, in order.
    pub fn asked(&self) -> Vec<Asked> {
        let mut all: Vec<Asked> = Vec::new();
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
            let mut within = Vec::new();
            let mut up = mark.up;
            while let Some(around) = up.and_then(|n| self.get(n)) {
                if around.act == Act::Each {
                    within.insert(0, around.path.join("."));
                }
                up = around.up;
            }
            let name = path.join(".");
            let same = |a: &&mut Asked| {
                // A text is also what a value has, and whether there is anything can be said of all.
                let one = a.sort.min(sort) == Sort::Flag || a.sort.max(sort) <= Sort::Value;
                a.name == name && a.within == within && (one || a.sort == sort)
            };
            match all.iter_mut().find(same) {
                Some(asked) => asked.sort = asked.sort.max(sort),
                None => all.push(Asked { name, sort, within }),
            }
        }
        all
    }

    /// What is wrong with the marks if these are the fields.
    pub fn check(&self, fields: &Fields) -> Vec<Problem> {
        let mut problems = Vec::new();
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
            match self.sort(mark, fields, &around) {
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
        around: &[&'f Fields],
    ) -> Result<Option<&'f Fields>, Fault> {
        let missing = |name: &str| {
            if fields.deep(name) {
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
