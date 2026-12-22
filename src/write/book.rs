use std::io::Write;

use jiff::civil::DateTime;

use super::{Column, Value, WorkbookOptions};
use crate::date;
use crate::error::{Error, Limit, Wrong};
use crate::number;
use crate::xml::{allowed, escape};
use crate::zip;

/// The size of a sheet (ISO/IEC 29500-1 18.3.1.73 and 18.3.1.4).
pub(crate) const ROWS: u32 = 1_048_576;
pub(crate) const COLUMNS: usize = 16_384;
pub(crate) const TEXT: usize = 32_767;
const LINKS: usize = 65_530;
/// Rows looked at for how wide the columns are, and the bytes they may have.
const LOOKED_AT: u32 = 1000;
const FULL: usize = 64 << 10;
const HELD: usize = 1 << 20;

/// The sheet of what people may choose from.
const CHOICES: &str = "_choices";

const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006";

/// How a cell looks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Look {
    format: String,
    wrap: bool,
    bold: bool,
    link: bool,
}

/// What a value is, for how it looks; the currency of an amount.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Text,
    Link,
    Number,
    Money([u8; 3]),
    Date,
    DateTime,
    Time,
    Duration,
}

struct Place {
    column: Column,
    letters: String,
    widest: usize,
    /// Looks of this column found before.
    looks: Vec<(Sort, u32)>,
}

struct Open {
    places: Vec<Place>,
    rows: u32,
    links: Vec<(String, String)>,
    /// Rows wait in `text` until the columns are known to be so wide.
    held: bool,
}

struct Choices {
    /// Where they are asked for, and where they stand.
    sheet: usize,
    column: usize,
    all: Vec<String>,
}

pub(crate) struct Book<W: Write> {
    zip: zip::Writer<W>,
    options: WorkbookOptions,
    names: Vec<String>,
    open: Option<Open>,
    text: Vec<u8>,
    looks: Vec<Look>,
    choices: Vec<Choices>,
}

impl<W: Write> Book<W> {
    pub fn new(out: W, options: &WorkbookOptions) -> Result<Self, Error> {
        let mut zip = zip::Writer::new(out, options.level.clamp(1, 9));
        // What programs look at to tell what a file is comes first. Every part that is not named is a sheet, so it need not be known how many
        // there will be.
        let sheet = "application/vnd.openxmlformats-officedocument.spreadsheetml";
        let mut types = format!(
            "{HEAD}<Types xmlns=\"{PACKAGE}/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
             <Default Extension=\"xml\" ContentType=\"{sheet}.worksheet+xml\"/>\
             <Override PartName=\"/xl/workbook.xml\" ContentType=\"{sheet}.sheet.main+xml\"/>\
             <Override PartName=\"/xl/styles.xml\" ContentType=\"{sheet}.styles+xml\"/>"
        );
        let properties = options.creator.is_some() || options.created.is_some();
        let mut root = format!(
            "{HEAD}<Relationships xmlns=\"{PACKAGE}/relationships\"><Relationship Id=\"rId1\" Type=\"{OFFICE}/officeDocument\" Target=\"xl/workbook.xml\"/>"
        );
        if properties {
            types.push_str("<Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>");
            root.push_str(&format!("<Relationship Id=\"rId2\" Type=\"{PACKAGE}/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>"));
        }
        types.push_str("</Types>");
        root.push_str("</Relationships>");
        zip.part(crate::package::TYPES, types.as_bytes())?;
        zip.part("_rels/.rels", root.as_bytes())?;
        if properties {
            zip.part("docProps/core.xml", &core(options))?;
        }
        Ok(Self {
            zip,
            options: options.clone(),
            names: Vec::new(),
            open: None,
            text: Vec::with_capacity(FULL * 2),
            // The first is that of cells without one.
            looks: vec![Look::default()],
            choices: Vec::new(),
        })
    }

    pub fn sheet(&mut self, name: &str, columns: Vec<Column>) -> Result<(), Error> {
        let same = |other: &String| other.to_lowercase() == name.to_lowercase();
        if name == CHOICES
            || !(1..=31).contains(&name.encode_utf16().count())
            || name.contains(['[', ']', ':', '*', '?', '/', '\\'])
            || name.starts_with('\'')
            || name.ends_with('\'')
            || !name.chars().all(|c| allowed(c) && !c.is_control())
            || self.names.iter().any(same)
        {
            return Err(Error::BadName(name.to_owned()));
        }
        if columns.len() > COLUMNS {
            return Err(Error::TooLarge(Limit::Columns));
        }
        self.close()?;
        self.begin(name, columns)
    }

    fn begin(&mut self, name: &str, columns: Vec<Column>) -> Result<(), Error> {
        let sheet = self.names.len();
        for (column, c) in columns
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.choices.is_empty())
        {
            let all = c.choices.clone();
            self.choices.push(Choices { sheet, column, all });
        }
        let places = columns.into_iter().enumerate().map(|(n, column)| Place {
            column,
            letters: letters(n),
            widest: 0,
            looks: Vec::new(),
        });
        self.names.push(name.to_owned());
        self.zip
            .begin(&format!("xl/worksheets/sheet{}.xml", self.names.len()))?;
        self.open = Some(Open {
            places: places.collect(),
            rows: 0,
            links: Vec::new(),
            held: true,
        });
        let bold = self.look(Look {
            bold: true,
            ..Look::default()
        });
        self.header(bold)
    }

    fn header(&mut self, bold: u32) -> Result<(), Error> {
        let Some(open) = &mut self.open else {
            return Err(Error::NoSheet);
        };
        if open.places.is_empty() || open.places.iter().all(|p| p.column.name.is_empty()) {
            return Ok(());
        }
        open.rows = 1;
        self.text.extend_from_slice(b"<row r=\"1\">");
        for (column, place) in open.places.iter_mut().enumerate() {
            let name = std::mem::take(&mut place.column.name);
            if !name.is_empty() {
                place.widest = wide(&name);
                text_cell(&mut self.text, &place.letters, b"1", bold, &name).map_err(|wrong| {
                    Error::BadValue {
                        row: 1,
                        column,
                        wrong,
                    }
                })?;
            }
        }
        self.text.extend_from_slice(b"</row>");
        Ok(())
    }

    fn look(&mut self, look: Look) -> u32 {
        let at = self.looks.iter().position(|l| *l == look);
        at.unwrap_or_else(|| {
            self.looks.push(look);
            self.looks.len() - 1
        }) as u32
    }

    pub fn row<'v>(&mut self, values: impl Iterator<Item = Value<'v>>) -> Result<(), Error> {
        let Some(mut open) = self.open.take() else {
            return Err(Error::NoSheet);
        };
        let done = self.put(&mut open, values);
        self.open = Some(open);
        done
    }

    fn put<'v>(
        &mut self,
        open: &mut Open,
        values: impl Iterator<Item = Value<'v>>,
    ) -> Result<(), Error> {
        if open.rows == ROWS {
            return Err(Error::TooLarge(Limit::Output));
        }
        let (from, links) = (self.text.len(), open.links.len());
        let mut digits = [0; 10];
        let digits = decimal(open.rows + 1, &mut digits);
        self.text.extend_from_slice(b"<row r=\"");
        self.text.extend_from_slice(digits);
        self.text.extend_from_slice(b"\">");
        for (column, value) in values.enumerate() {
            let done = match open.places.get_mut(column) {
                Some(place) => self.cell(place, digits, value, open.held, &mut open.links),
                None => Err(Wrong::Columns),
            };
            if let Err(wrong) = done {
                self.text.truncate(from);
                open.links.truncate(links);
                let row = u64::from(open.rows) + 1;
                return Err(Error::BadValue { row, column, wrong });
            }
        }
        self.text.extend_from_slice(b"</row>");
        open.rows += 1;
        if open.held {
            if open.rows > LOOKED_AT || self.text.len() > HELD {
                self.release(open)?;
            }
        } else if self.text.len() > FULL {
            self.zip.write(&self.text)?;
            self.text.clear();
        }
        Ok(())
    }

    /// Writes what stands before the rows, now that it is known how wide the columns are, and the rows that waited for it.
    fn release(&mut self, open: &mut Open) -> Result<(), Error> {
        open.held = false;
        let mut head = format!(
            "{HEAD}<worksheet xmlns=\"{MAIN}\" xmlns:r=\"{OFFICE}\"><sheetViews><sheetView workbookViewId=\"0\""
        );
        if self.names.len() == 1 {
            head.push_str(" tabSelected=\"1\"");
        }
        if self.options.freeze && open.rows > 0 {
            head.push_str("><pane ySplit=\"1\" topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/></sheetView>");
        } else {
            head.push_str("/>");
        }
        head.push_str("</sheetViews>");
        if !open.places.is_empty() {
            head.push_str("<cols>");
            for (n, place) in open.places.iter_mut().enumerate() {
                let n = n + 1;
                // Room for the arrow of the filter.
                let wide = (place.widest as f64 + 3.0).clamp(8.0, 60.0);
                let wide = place.column.width.unwrap_or(wide);
                head.push_str(&format!(
                    "<col min=\"{n}\" max=\"{n}\" width=\"{wide}\" customWidth=\"1\""
                ));
                if let Some(format) = &place.column.format {
                    let style = self.look(Look {
                        format: format.clone(),
                        wrap: place.column.wrap,
                        ..Look::default()
                    });
                    head.push_str(&format!(" style=\"{style}\""));
                }
                head.push_str("/>");
            }
            head.push_str("</cols>");
        }
        head.push_str("<sheetData>");
        self.zip.write(head.as_bytes())?;
        self.zip.write(&self.text)?;
        self.text.clear();
        self.text.shrink_to(FULL * 2);
        Ok(())
    }

    fn cell(
        &mut self,
        place: &mut Place,
        row: &[u8],
        value: Value<'_>,
        held: bool,
        links: &mut Vec<(String, String)>,
    ) -> Result<(), Wrong> {
        let out = &mut self.text;
        let sort = match value {
            Value::Empty | Value::Text("") => return Ok(()),
            Value::Bool(yes) => {
                open_cell(out, &place.letters, row, 0);
                out.extend_from_slice(b" t=\"b\"><v>");
                out.push(b'0' + u8::from(yes));
                out.extend_from_slice(b"</v></c>");
                return Ok(());
            }
            Value::Text(_) => Sort::Text,
            Value::Link(_, to) => {
                let to = to.to_ascii_lowercase();
                let safe = ["http://", "https://", "mailto:"]
                    .iter()
                    .any(|s| to.starts_with(s));
                if safe && links.len() < LINKS && to.len() <= 2079 {
                    Sort::Link
                } else {
                    Sort::Text
                }
            }
            Value::Number(s) if !number::is_decimal(s) => return Err(Wrong::Number),
            Value::Number(s) if number::weight(s) > 15 => Sort::Text,
            Value::Int(n) if n.unsigned_abs() >= 1_000_000_000_000_000 => Sort::Text,
            Value::Number(_) | Value::Int(_) => Sort::Number,
            Value::Money(_, currency) => {
                number::decimals(currency).ok_or(Wrong::Currency)?;
                Sort::Money(currency.as_bytes().try_into().unwrap_or_default())
            }
            Value::Date(day) if date::number(day).is_none() => Sort::Text,
            Value::DateTime(at) if date::number(at.date()).is_none() => Sort::Text,
            Value::Date(_) => Sort::Date,
            Value::DateTime(_) => Sort::DateTime,
            Value::Time(_) => Sort::Time,
            Value::Duration(_) => Sort::Duration,
        };
        let found = place.looks.iter().find(|(s, _)| *s == sort);
        let style = if let Some((_, style)) = found {
            *style
        } else {
            let style = self.look(look(&place.column, sort));
            place.looks.push((sort, style));
            style
        };
        let out = &mut self.text;
        if sort == Sort::Text || sort == Sort::Link {
            let kept;
            let text = match value {
                Value::Text(s) | Value::Number(s) => s,
                Value::Link(s, to) => {
                    if sort == Sort::Link {
                        let row = std::str::from_utf8(row).unwrap_or_default();
                        links.push((format!("{}{row}", place.letters), to.to_owned()));
                    }
                    s
                }
                Value::Int(n) => {
                    kept = n.to_string();
                    &kept
                }
                Value::Date(day) => {
                    kept = day.to_string();
                    &kept
                }
                Value::DateTime(at) => {
                    kept = at.to_string();
                    &kept
                }
                Value::Empty
                | Value::Money(..)
                | Value::Bool(_)
                | Value::Time(_)
                | Value::Duration(_) => "",
            };
            if held {
                place.widest = place.widest.max(wide(text));
            }
            return text_cell(out, &place.letters, row, style, text);
        }
        open_cell(out, &place.letters, row, style);
        out.extend_from_slice(b"><v>");
        let from = out.len();
        // Writing into a Vec never fails.
        let day = |at: DateTime| {
            date::number(at.date()).unwrap_or(0) as f64
                + date::millis(at.time()) as f64 / 86_400_000.0
        };
        let mut shown = 0;
        let _ = match value {
            Value::Number(s) => out.write_all(s.as_bytes()),
            Value::Int(n) => write!(out, "{n}"),
            Value::Money(amount, currency) => {
                number::scaled(amount, number::decimals(currency).unwrap_or(2), out);
                shown = if place.column.currency { 4 } else { 0 };
                Ok(())
            }
            Value::Date(d) => {
                shown = 5;
                write!(out, "{}", date::number(d).unwrap_or(0))
            }
            Value::DateTime(at) => {
                shown = 2;
                write!(out, "{}", day(at))
            }
            Value::Time(at) => write!(out, "{}", date::millis(at) as f64 / 86_400_000.0),
            Value::Duration(long) => write!(out, "{}", long.as_millis() as f64 / 86_400_000.0),
            Value::Empty | Value::Text(_) | Value::Bool(_) | Value::Link(..) => Ok(()),
        };
        if held {
            // Separators between the thousands, one for three digits.
            let long = (out.len() - from).min(20);
            place.widest = place.widest.max(long + long / 4 + shown);
        }
        out.extend_from_slice(b"</v></c>");
        Ok(())
    }

    /// Ends the sheet that is open.
    fn close(&mut self) -> Result<(), Error> {
        let Some(mut open) = self.open.take() else {
            return Ok(());
        };
        if open.held {
            self.release(&mut open)?;
        }
        let out = &mut self.text;
        out.extend_from_slice(b"</sheetData>");
        let sheet = self.names.len() - 1;
        let last = letters(open.places.len().saturating_sub(1));
        if self.options.filter && open.rows > 0 && !open.places.is_empty() {
            let _ = write!(out, "<autoFilter ref=\"A1:{last}{}\"/>", open.rows);
        }
        let mine: Vec<_> = self
            .choices
            .iter()
            .enumerate()
            .filter(|(_, c)| c.sheet == sheet)
            .collect();
        if !mine.is_empty() {
            let _ = write!(out, "<dataValidations count=\"{}\">", mine.len());
            for (n, choices) in mine {
                let column = letters(choices.column);
                let _ = write!(
                    out,
                    "<dataValidation type=\"list\" allowBlank=\"1\" showErrorMessage=\"1\" sqref=\"{column}2:{column}{ROWS}\"><formula1>{}!${1}$1:${1}${2}</formula1></dataValidation>",
                    CHOICES,
                    letters(n),
                    choices.all.len()
                );
            }
            out.extend_from_slice(b"</dataValidations>");
        }
        if !open.links.is_empty() {
            out.extend_from_slice(b"<hyperlinks>");
            for (n, (cell, _)) in open.links.iter().enumerate() {
                let _ = write!(out, "<hyperlink ref=\"{cell}\" r:id=\"rId{}\"/>", n + 1);
            }
            out.extend_from_slice(b"</hyperlinks>");
        }
        out.extend_from_slice(b"</worksheet>");
        self.zip.write(out)?;
        out.clear();
        self.zip.end()?;
        if !open.links.is_empty() {
            let mut all =
                format!("{HEAD}<Relationships xmlns=\"{PACKAGE}/relationships\">").into_bytes();
            for (n, (_, to)) in open.links.iter().enumerate() {
                let _ = write!(
                    all,
                    "<Relationship Id=\"rId{}\" Type=\"{OFFICE}/hyperlink\" Target=\"",
                    n + 1
                );
                escape(to, &mut all);
                all.extend_from_slice(b"\" TargetMode=\"External\"/>");
            }
            all.extend_from_slice(b"</Relationships>");
            let part = format!("xl/worksheets/_rels/sheet{}.xml.rels", self.names.len());
            self.zip.part(&part, &all)?;
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<W, Error> {
        if self.names.is_empty() {
            return Err(Error::NoSheet);
        }
        self.close()?;
        let shown = self.names.len();
        if !self.choices.is_empty() {
            self.choices_sheet()?;
        }
        let mut book =
            format!("{HEAD}<workbook xmlns=\"{MAIN}\" xmlns:r=\"{OFFICE}\"><sheets>").into_bytes();
        let mut relations =
            format!("{HEAD}<Relationships xmlns=\"{PACKAGE}/relationships\">").into_bytes();
        for (n, name) in self.names.iter().enumerate() {
            let id = n + 1;
            book.extend_from_slice(b"<sheet name=\"");
            escape(name, &mut book);
            let hidden = if n >= shown { " state=\"hidden\"" } else { "" };
            let _ = write!(book, "\" sheetId=\"{id}\"{hidden} r:id=\"rId{id}\"/>");
            let _ = write!(
                relations,
                "<Relationship Id=\"rId{id}\" Type=\"{OFFICE}/worksheet\" Target=\"worksheets/sheet{id}.xml\"/>"
            );
        }
        book.extend_from_slice(b"</sheets></workbook>");
        let id = self.names.len() + 1;
        let _ = write!(
            relations,
            "<Relationship Id=\"rId{id}\" Type=\"{OFFICE}/styles\" Target=\"styles.xml\"/></Relationships>"
        );
        self.zip.part("xl/workbook.xml", &book)?;
        self.zip.part("xl/_rels/workbook.xml.rels", &relations)?;
        self.zip.part("xl/styles.xml", &self.styles())?;
        self.zip.finish()
    }

    /// What people may choose from stands in a sheet nobody sees: in the rule itself there is room for 255 characters.
    fn choices_sheet(&mut self) -> Result<(), Error> {
        let lists: Vec<Vec<String>> = self
            .choices
            .iter_mut()
            .map(|c| std::mem::take(&mut c.all))
            .collect();
        self.options.freeze = false;
        self.options.filter = false;
        self.begin(CHOICES, lists.iter().map(|_| Column::new("")).collect())?;
        let most = lists.iter().map(Vec::len).max().unwrap_or(0);
        for n in 0..most {
            self.row(
                lists
                    .iter()
                    .map(|l| l.get(n).map_or(Value::Empty, |s| Value::Text(s))),
            )?;
        }
        self.choices.clear();
        self.close()
    }

    fn styles(&self) -> Vec<u8> {
        let mut out = format!("{HEAD}<styleSheet xmlns=\"{MAIN}\">").into_bytes();
        let formats: Vec<&str> = self.looks.iter().map(|l| l.format.as_str()).collect();
        let own = |f: &&str| !f.is_empty() && *f != "@";
        let count = formats.iter().filter(|f| own(f)).count();
        if count > 0 {
            let _ = write!(out, "<numFmts count=\"{count}\">");
            for (n, format) in formats.iter().enumerate().filter(|(_, f)| own(f)) {
                let _ = write!(out, "<numFmt numFmtId=\"{}\" formatCode=\"", 164 + n);
                escape(format, &mut out);
                out.extend_from_slice(b"\"/>");
            }
            out.extend_from_slice(b"</numFmts>");
        }
        let font = "<sz val=\"11\"/>";
        let name = "<name val=\"Calibri\"/><family val=\"2\"/>";
        let _ = write!(
            out,
            "<fonts count=\"3\"><font>{font}{name}</font><font><b/>{font}{name}</font><font><u/>{font}<color rgb=\"FF0563C1\"/>{name}</font></fonts>\
             <fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills>\
             <borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders>\
             <cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"{}\">",
            self.looks.len()
        );
        for (n, look) in self.looks.iter().enumerate() {
            let format = match look.format.as_str() {
                "" => 0,
                "@" => 49,
                _ => 164 + n,
            };
            let font = if look.link { 2 } else { usize::from(look.bold) };
            let _ = write!(
                out,
                "<xf numFmtId=\"{format}\" fontId=\"{font}\" fillId=\"0\" borderId=\"0\" xfId=\"0\""
            );
            if format > 0 {
                out.extend_from_slice(b" applyNumberFormat=\"1\"");
            }
            if font > 0 {
                out.extend_from_slice(b" applyFont=\"1\"");
            }
            if look.wrap {
                out.extend_from_slice(
                    b" applyAlignment=\"1\"><alignment vertical=\"top\" wrapText=\"1\"/></xf>",
                );
            } else {
                out.extend_from_slice(b"/>");
            }
        }
        out.extend_from_slice(b"</cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>");
        out
    }
}

fn look(column: &Column, sort: Sort) -> Look {
    let thousands = |decimals: u8| {
        let point = if decimals > 0 { "." } else { "" };
        format!("#,##0{point}{}", "0".repeat(usize::from(decimals)))
    };
    let usual = match sort {
        Sort::Text | Sort::Link => String::new(),
        Sort::Number => column.decimals.map_or_else(String::new, thousands),
        Sort::Money(currency) => {
            let currency = std::str::from_utf8(&currency).unwrap_or_default();
            let mut format = thousands(number::decimals(currency).unwrap_or(2));
            if column.currency {
                format = format!("{format} \"{currency}\"");
            }
            format
        }
        Sort::Date => "yyyy-mm-dd".to_owned(),
        Sort::DateTime => "yyyy-mm-dd hh:mm:ss".to_owned(),
        Sort::Time => "hh:mm:ss".to_owned(),
        Sort::Duration => "[h]:mm:ss".to_owned(),
    };
    let own = column
        .format
        .as_deref()
        .filter(|f| !matches!(sort, Sort::Text | Sort::Link) || *f == "@");
    Look {
        format: own.map_or(usual, str::to_owned),
        wrap: column.wrap,
        bold: false,
        link: sort == Sort::Link,
    }
}

fn core(options: &WorkbookOptions) -> Vec<u8> {
    let mut out = format!(
        "{HEAD}<cp:coreProperties xmlns:cp=\"{PACKAGE}/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">"
    )
    .into_bytes();
    if let Some(who) = &options.creator {
        out.extend_from_slice(b"<dc:creator>");
        let who: String = who.chars().filter(|c| allowed(*c)).collect();
        escape(&who, &mut out);
        out.extend_from_slice(b"</dc:creator>");
    }
    if let Some(at) = options.created {
        let at = at.strftime("%Y-%m-%dT%H:%M:%SZ");
        let _ = write!(
            out,
            "<dcterms:created xsi:type=\"dcterms:W3CDTF\">{at}</dcterms:created>"
        );
    }
    out.extend_from_slice(b"</cp:coreProperties>");
    out
}

/// The letters of a column, from 0.
pub(crate) fn letters(column: usize) -> String {
    let mut n = column + 1;
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(char::from(b'A' + (n % 26) as u8));
        n /= 26;
    }
    out.iter().rev().collect()
}

/// The digits of a number, in the end of `to`.
fn decimal(mut n: u32, to: &mut [u8; 10]) -> &[u8] {
    let mut from = to.len();
    for b in to.iter_mut().rev() {
        *b = b'0' + (n % 10) as u8;
        n /= 10;
        from -= 1;
        if n == 0 {
            break;
        }
    }
    to.get(from..).unwrap_or_default()
}

fn open_cell(out: &mut Vec<u8>, letters: &str, row: &[u8], style: u32) {
    out.extend_from_slice(b"<c r=\"");
    out.extend_from_slice(letters.as_bytes());
    out.extend_from_slice(row);
    out.push(b'"');
    if style > 0 {
        out.extend_from_slice(b" s=\"");
        out.extend_from_slice(decimal(style, &mut [0; 10]));
        out.push(b'"');
    }
}

fn text_cell(
    out: &mut Vec<u8>,
    letters: &str,
    row: &[u8],
    style: u32,
    text: &str,
) -> Result<(), Wrong> {
    if text.len() > TEXT && text.encode_utf16().count() > TEXT {
        return Err(Wrong::Long);
    }
    open_cell(out, letters, row, style);
    out.extend_from_slice(b" t=\"inlineStr\"><is><t");
    let space = |b: Option<&u8>| b.is_some_and(u8::is_ascii_whitespace);
    if space(text.as_bytes().first()) || space(text.as_bytes().last()) {
        out.extend_from_slice(b" xml:space=\"preserve\"");
    }
    out.push(b'>');
    characters(text, out);
    out.extend_from_slice(b"</t></is></c>");
    Ok(())
}

/// The text of a cell: characters XML cannot hold are written _x0008_, and what looks like that is written _x005F_x0008_.
pub(crate) fn characters(text: &str, out: &mut Vec<u8>) {
    let bytes = text.as_bytes();
    let mut from = 0;
    for (i, b) in bytes.iter().enumerate() {
        let kept: &[u8] = match b {
            b'&' => b"&amp;",
            b'<' => b"&lt;",
            b'>' => b"&gt;",
            b'\t'
            | b'\n'
            | 0x20..=0x25
            | 0x27..=0x3B
            | 0x3D
            | 0x3F..=0x5E
            | 0x60..=0xEE
            | 0xF0.. => continue,
            b'_' => {
                let code = bytes.get(i + 2..i + 6).unwrap_or_default();
                if bytes.get(i + 1) != Some(&b'x')
                    || bytes.get(i + 6) != Some(&b'_')
                    || !code.iter().all(u8::is_ascii_hexdigit)
                {
                    continue;
                }
                b"_x005F_"
            }
            // U+FFFE and U+FFFF, the only two of three bytes that are not allowed.
            0xEF => {
                match bytes.get(i..i + 3) {
                    Some(b"\xEF\xBF\xBE") => out_of(out, bytes, from, i, b"_xFFFE_"),
                    Some(b"\xEF\xBF\xBF") => out_of(out, bytes, from, i, b"_xFFFF_"),
                    _ => continue,
                }
                from = i + 3;
                continue;
            }
            0x00..=0x1F => {
                out.extend_from_slice(bytes.get(from..i).unwrap_or_default());
                let _ = write!(out, "_x{b:04X}_"); // Writing into a Vec never fails.
                from = i + 1;
                continue;
            }
        };
        out_of(out, bytes, from, i, kept);
        from = i + 1;
    }
    out.extend_from_slice(bytes.get(from..).unwrap_or_default());
}

fn out_of(out: &mut Vec<u8>, bytes: &[u8], from: usize, to: usize, kept: &[u8]) {
    out.extend_from_slice(bytes.get(from..to).unwrap_or_default());
    out.extend_from_slice(kept);
}

/// How many digits wide the widest line of a text is: letters of East Asia take two.
fn wide(text: &str) -> usize {
    let line = |s: &str| {
        s.chars()
            .take(100)
            .map(|c| 1 + usize::from(matches!(c, '\u{1100}'..='\u{115F}' | '\u{2E80}'..='\u{A4CF}' | '\u{AC00}'..='\u{D7A3}' | '\u{F900}'..='\u{FAFF}' | '\u{FE30}'..='\u{FE6F}' | '\u{FF00}'..='\u{FF60}' | '\u{FFE0}'..='\u{FFE6}' | '\u{1F300}'..='\u{1FAFF}' | '\u{20000}'..='\u{3FFFD}')))
            .sum()
    };
    text.lines().map(line).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_have_letters() {
        for (n, is) in [
            (0, "A"),
            (25, "Z"),
            (26, "AA"),
            (701, "ZZ"),
            (702, "AAA"),
            (16_383, "XFD"),
        ] {
            assert_eq!(letters(n), is);
        }
        assert_eq!(decimal(0, &mut [0; 10]), b"0");
        assert_eq!(decimal(1_048_576, &mut [0; 10]), b"1048576");
        assert_eq!(decimal(u32::MAX, &mut [0; 10]), b"4294967295");
    }

    #[test]
    fn a_text_keeps_every_character() {
        for (text, kept) in [
            ("a<b>&c", "a&lt;b&gt;&amp;c"),
            ("\u{8}\r\n\t", "_x0008__x000D_\n\t"),
            ("_x0041_", "_x005F_x0041_"),
            ("_x00", "_x00"),
            ("中文\u{FFFF}，ﬁ", "中文_xFFFF_，ﬁ"),
        ] {
            let mut out = Vec::new();
            characters(text, &mut out);
            assert_eq!(String::from_utf8(out).unwrap(), kept);
        }
        assert_eq!(wide("ab\n中文字"), 6);
    }
}
