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
        let name = |part: &Part| match part {
            Part::Document => "document",
            Part::Header => "header",
            Part::Footer => "footer",
            Part::Footnotes => "footnotes",
            Part::Endnotes => "endnotes",
        };
        match self {
            Self::Paragraph { part, number } => write!(f, "{}, paragraph {number}", name(part)),
            Self::Table {
                part,
                table,
                row,
                column,
            } => write!(f, "{}, table {table}, row {row}, cell {column}", name(part)),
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
            shown: shown.to_owned(),
            place,
            up: None,
            node: None,
            alone: false,
        });
        Some(self.all.len() as u32 - 1)
    }

    pub fn problem(&mut self, fault: Fault, mark: &str, place: Place) {
        let problem = Problem {
            fault,
            mark: mark.to_owned(),
            place,
        };
        // Word keeps text boxes twice, and a change in every run it touched.
        if !self.problems.contains(&problem) {
            self.problems.push(problem);
        }
    }

    pub fn wrong(&mut self, fault: Fault, mark: u32) {
        if let Some(mark) = self.get(mark).cloned() {
            self.problem(fault, &mark.shown, mark.place);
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

    /// The names of the fields that are asked for, each once, in order.
    pub fn names(&self) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for mark in self.all.iter().filter(|m| m.act != Act::End) {
            let name = mark.path.join(".");
            if !all.contains(&name) {
                all.push(name);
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
