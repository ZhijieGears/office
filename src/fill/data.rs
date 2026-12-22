use std::borrow::Cow;

use crate::write::Value;

/// What a field holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Data<'a> {
    /// Nothing.
    #[default]
    None,
    /// A text, as it is to be read.
    Text(Cow<'a, str>),
    /// A text, and the value behind it for cells that are to be reckoned with. `Value::Bool(false)` counts as nothing for `{{?…}}`.
    Value(Cow<'a, str>, Value<'a>),
    /// The bytes of a PNG, JPEG or GIF.
    Picture(Cow<'a, [u8]>),
    /// Fields of its own.
    Record(Record<'a>),
    /// Rows.
    List(List<'a>),
}

impl Data<'_> {
    /// Whether there is anything in it.
    pub(crate) fn is_there(&self) -> bool {
        match self {
            Self::None | Self::Value(_, Value::Bool(false)) => false,
            Self::Text(s) => !s.is_empty(),
            Self::Value(s, v) => !s.is_empty() || !matches!(v, Value::Empty | Value::Text("")),
            Self::Picture(bytes) => !bytes.is_empty(),
            Self::Record(r) => !r.fields.is_empty(),
            Self::List(l) => l.rows > 0,
        }
    }
}

impl<'a> From<&'a str> for Data<'a> {
    fn from(s: &'a str) -> Self {
        Self::Text(s.into())
    }
}

impl From<String> for Data<'_> {
    fn from(s: String) -> Self {
        Self::Text(s.into())
    }
}

/// `true` or `false`, for `{{?…}}`.
impl From<bool> for Data<'_> {
    fn from(yes: bool) -> Self {
        Self::Value(if yes { "true" } else { "false" }.into(), Value::Bool(yes))
    }
}

impl<'a> From<Record<'a>> for Data<'a> {
    fn from(r: Record<'a>) -> Self {
        Self::Record(r)
    }
}

impl<'a> From<List<'a>> for Data<'a> {
    fn from(l: List<'a>) -> Self {
        Self::List(l)
    }
}

impl<'a, T: Into<Data<'a>>> From<Option<T>> for Data<'a> {
    fn from(data: Option<T>) -> Self {
        data.map_or(Self::None, Into::into)
    }
}

/// Fields by their names.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Record<'a> {
    fields: Vec<(Cow<'a, str>, Data<'a>)>,
}

impl<'a> Record<'a> {
    /// One without fields.
    pub fn new() -> Self {
        Self::default()
    }

    /// Gives a field something to hold, in place of what it held.
    pub fn set(&mut self, name: impl Into<Cow<'a, str>>, data: impl Into<Data<'a>>) -> &mut Self {
        let (name, data) = (name.into(), data.into());
        match self.fields.iter_mut().find(|(n, _)| *n == name) {
            Some((_, old)) => *old = data,
            None => self.fields.push((name, data)),
        }
        self
    }

    fn get(&self, name: &str) -> Option<&Data<'a>> {
        self.fields.iter().find(|(n, _)| n == name).map(|(_, d)| d)
    }
}

/// Rows that all have the same fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct List<'a> {
    names: Vec<Cow<'a, str>>,
    cells: Vec<Data<'a>>,
    rows: usize,
}

impl<'a> List<'a> {
    /// One without rows, by the names of its fields.
    pub fn new<S: Into<Cow<'a, str>>>(names: impl IntoIterator<Item = S>) -> Self {
        Self {
            names: names.into_iter().map(Into::into).collect(),
            ..Self::default()
        }
    }

    /// Adds a row, in the order of the names. Fields left out hold nothing; more than there are names are not taken.
    pub fn push<D: Into<Data<'a>>>(&mut self, row: impl IntoIterator<Item = D>) {
        self.rows += 1;
        let row = row.into_iter().map(Into::into).take(self.names.len());
        self.cells.extend(row);
        self.cells
            .resize_with(self.rows * self.names.len(), Data::default);
    }

    /// How many rows it has.
    pub fn len(&self) -> usize {
        self.rows
    }

    /// Whether it has none.
    pub fn is_empty(&self) -> bool {
        self.rows == 0
    }

    fn get(&self, row: usize, name: &str) -> Option<&Data<'a>> {
        let column = self.names.iter().position(|n| n == name)?;
        self.cells.get(row * self.names.len() + column)
    }
}

#[derive(Clone, Copy)]
enum Level<'d> {
    Record(&'d Record<'d>),
    Row(&'d List<'d>, usize),
}

/// Where a name is looked for: in the innermost row first.
#[derive(Clone, Copy)]
pub(crate) struct Scope<'s, 'd> {
    up: Option<&'s Scope<'s, 'd>>,
    level: Level<'d>,
}

/// What a name leads to.
#[derive(Clone, Copy)]
pub(crate) enum Found<'d> {
    Nothing,
    Data(&'d Data<'d>),
    /// The value behind the text was asked for.
    Value(&'d Value<'d>),
}

impl<'s, 'd> Scope<'s, 'd> {
    pub fn new(record: &'d Record<'d>) -> Self {
        Self {
            up: None,
            level: Level::Record(record),
        }
    }

    pub fn row(&'s self, list: &'d List<'d>, row: usize) -> Scope<'s, 'd> {
        Scope {
            up: Some(self),
            level: Level::Row(list, row),
        }
    }

    fn first(&self, name: &str) -> Option<&'d Data<'d>> {
        let mut at = Some(self);
        while let Some(scope) = at {
            let found = match scope.level {
                Level::Record(record) => record.get(name),
                Level::Row(list, row) => list.get(row, name),
            };
            if found.is_some() {
                return found;
            }
            at = scope.up;
        }
        None
    }

    /// The row of a list that is being filled in.
    fn row_of(&self, list: &List<'_>) -> Option<usize> {
        let mut at = Some(self);
        while let Some(scope) = at {
            match scope.level {
                Level::Row(l, row) if std::ptr::eq(l, list) => return Some(row),
                Level::Row(..) | Level::Record(_) => at = scope.up,
            }
        }
        None
    }

    /// Follows a name; `number` is the word that asks for the value of what is before it, unless there is a field of that name.
    pub fn find(&self, path: &[String], number: &str) -> Found<'d> {
        let Some((first, rest)) = path.split_first() else {
            return Found::Nothing;
        };
        let Some(mut data) = self.first(first) else {
            return Found::Nothing;
        };
        for (n, step) in rest.iter().enumerate() {
            let next = match data {
                Data::Record(record) => record.get(step),
                Data::List(list) => self.row_of(list).and_then(|row| list.get(row, step)),
                Data::Value(_, value) if n + 1 == rest.len() && step == number => {
                    return Found::Value(value);
                }
                Data::Text(_) if n + 1 == rest.len() && step == number => {
                    return Found::Data(data);
                }
                Data::None | Data::Text(_) | Data::Value(..) | Data::Picture(_) => None,
            };
            let Some(next) = next else {
                return Found::Nothing;
            };
            data = next;
        }
        Found::Data(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_looked_for_from_the_inside_out() {
        let mut city = Record::new();
        city.set("city", "Köln").set("number", "7");
        let mut lines = List::new(["item", "price"]);
        lines.push([Data::from("Bolt"), Data::Value("€ 1".into(), Value::Int(1))]);
        lines.push(["Nut"]);
        let mut all = Record::new();
        all.set("item", "outer").set("customer", city);
        all.set("lines", lines).set("late", None::<&str>);
        let scope = Scope::new(&all);
        let text = |scope: &Scope<'_, '_>, name: &str| {
            let path: Vec<String> = name.split('.').map(str::to_owned).collect();
            match scope.find(&path, "number") {
                Found::Data(Data::Text(s) | Data::Value(s, _)) => s.to_string(),
                Found::Data(d) => format!("{}", d.is_there()),
                Found::Value(v) => format!("{v:?}"),
                Found::Nothing => "-".to_owned(),
            }
        };
        assert_eq!(text(&scope, "item"), "outer");
        assert_eq!(text(&scope, "customer.city"), "Köln");
        // A field of that name is meant before the value is.
        assert_eq!(text(&scope, "customer.number"), "7");
        assert_eq!(text(&scope, "lines.item"), "-");
        assert_eq!(text(&scope, "late"), "false");
        let Some(Data::List(list)) = all.get("lines") else {
            panic!("no list");
        };
        let row = scope.row(list, 0);
        for (name, is) in [
            ("item", "Bolt"),
            ("lines.item", "Bolt"),
            ("price.number", "Int(1)"),
            ("price.other", "-"),
            ("item.number", "Bolt"),
            ("customer.city", "Köln"),
        ] {
            assert_eq!(text(&row, name), is, "{name}");
        }
        assert_eq!(text(&scope.row(list, 1), "price"), "false");
    }
}
