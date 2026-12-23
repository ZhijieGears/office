# office

Excel, CSV, Word and PowerPoint files for programs written in Rust:

- **Tables**: reads `.xlsx` and `.csv` row by row, and writes them row by row, in a few megabytes of memory however many rows there are. Feature `formats`: reads `.xls`, `.xlsb`, `.ods` too, and web pages that call themselves `.xls`.
- **Changes** (feature `edit`): puts values and notes into a workbook somebody made; all else in it stays.
- **Templates** (feature `template`): fills in Word and Excel files that people made themselves and marked with `{{field}}`.
- **Text** (feature `document`): what stands in a Word document or a PowerPoint presentation, as plain text, Markdown or structure.
- **Passwords** (feature `password`): opens files that are under one, and puts them under one.
- **Kinds**: tells what an Office file is by what is in it, not by its name.

Everything is a plain function: no thread is started, no file is opened, no clock is read, nothing is kept between calls. The same input gives the same bytes. There is no `unsafe` code in this crate.

What it does **not** do: reckon formulas, make pivot tables, run macros, turn files into PDF, read `.doc`, `.ppt` or `.odt`, write anything but `.xlsx`, `.csv` and `.docx`, fill in PowerPoint files, guess which column means what.

```toml
[dependencies]
office = { git = "https://github.com/ZhijieGears/office", tag = "v0.2.0", features = ["formats", "edit", "template", "document", "password"] }
```

Take only the features you use. Rows count from 1, as people see them; columns from 0. Colours are `0xRRGGBB`.

Coming from 0.1.0:

| Was | Is |
| --- | --- |
| Templates always there | Feature `template` |
| `WorkbookOptions { freeze, filter }` | `SheetOptions { freeze, filter }`, given to `sheet` in place of the name |
| `Header` is `Copy`, `Source::Workbook` | `Header` is `Clone`, `Source::Workbook(kind)` |
| `column(name)` finds the exact name | Whatever the case and the space in it |
| A web page called `.xls` read as CSV | `wrong_kind`, or read as a table with `formats` |
| `Money` of more than 15 digits written as a number that loses some | Written as text, like other long numbers |

## Read a table

```rust
use office::{Cell, ReadOptions, Reader};

let file = std::io::Cursor::new("name;born\nAnn;1990-05-01\n\nBob;\n");
let mut table = Reader::open(file, &ReadOptions::default())?;
assert_eq!(table.header(), ["name", "born"]);
let name = table.column("Name").unwrap_or(0);
let mut seen = Vec::new();
while let Some(row) = table.next()? {
    if let Cell::Text(text) = row.get(name) {
        seen.push(format!("{}: {text}", row.number()));
    }
}
assert_eq!(seen, ["2: Ann", "4: Bob"]);
# Ok::<(), office::Error>(())
```

With what is known of the file, every sort of cell, and the errors people can do something about:

```rust
use office::{Cell, Error, Header, Pick, ReadOptions, Reader, Source};

fn prices(file: impl std::io::Read + std::io::Seek) -> Result<Vec<String>, String> {
    let options = ReadOptions {
        sheet: Pick::Name("Prices".into()), // or Pick::First, Pick::At(0)
        header: Header::Names(vec!["article".into(), "price".into()]), // or First, At(3), None
        ..ReadOptions::default()
    };
    let mut table = Reader::open(file, &options).map_err(|e| match e {
        Error::NoSheet => "no sheet is called Prices".to_owned(),
        Error::NoHeader => "no row has the columns article and price".to_owned(),
        Error::WrongKind(kind) => format!("this is a .{} file", kind.extension()),
        Error::OpenQuote { line } => format!("line {line}: a quote is never closed"),
        other => other.to_string(), // its code and where: "damaged: xl/workbook.xml"
    })?;
    if let Source::Csv { encoding, delimiter } = table.source() {
        println!("{encoding}, {}", char::from(delimiter));
    }
    let mut all = Vec::new();
    while let Some(row) = table.next().map_err(|e| e.to_string())? {
        for cell in row.iter() {
            all.push(match cell {
                Cell::Empty => "-".into(),
                Cell::Text(text) | Cell::Number(text) | Cell::Error(text) => text.to_owned(),
                Cell::Bool(yes) => yes.to_string(),
                Cell::Date(day) => day.to_string(),          // jiff::civil::Date
                Cell::DateTime(at) => at.to_string(),        // jiff::civil::DateTime
                Cell::Time(at) => at.to_string(),            // jiff::civil::Time
                Cell::Duration(long) => long.to_string(),    // jiff::SignedDuration
            });
        }
    }
    Ok(all)
}
# assert!(prices(std::io::Cursor::new(b"%PDF-1.7")).is_err());
```

`Reader::open` takes anything that is `Read + Seek` and finds out itself what it is. Give it a `File` or a `Cursor`, not a `BufReader`: it has buffers of its own.

| Function of `Reader` | Gives |
| --- | --- |
| `open(file, &options)` | The table, with its header read |
| `next()` | The next row that has something in it, or `None` |
| `header()`, `column(name)` | The names of the columns, trimmed; the place of one, whatever the case and the space in it |
| `sheets()`, `current()`, `sheet(&pick, header)` | The sheets there are, each with `name` and `hidden`; which one is being read; goes to another, or to the beginning again |
| `source()` | `Workbook(kind)`, or `Csv` with its `encoding` and `delimiter` |
| `merged()` | Cells made one, once all rows are read: first and last of their `rows` and `columns` |
| `is_column_hidden(column)` | Whether people do not see it; known once a row was read |
| `pictures()` | The pictures of the sheet, each with `row`, `column`, `name`, `extension` and `bytes`: those that lie on it by their upper left corner, and those put into a cell by Excel or WPS Office. Only of `.xlsx`. The rows begin again behind it |
| `into_inner()` | The file back |

The `Row` and its cells live until the next `next()`. A `Row` has `number()` (what a spreadsheet shows at its side; empty rows count), `line()` (where it begins in a CSV file), `is_hidden()`, `len()`, `get(column)` (a `Cell` by value; `Cell::Empty` behind the last), `iter()`, `format(column)` (the number format, for example `0.00%`; empty for an empty cell and for `.ods`) and `formula(column)` (without its `=`, if `formulas` asked for it). Cells beyond the header are there as well; at the end of a row, those with only space in them are left out. `cell.text()` gives any cell as words, `cell.is_blank()` whether it has more than space.

| `ReadOptions` | Default | |
| --- | --- | --- |
| `sheet` | `Pick::First` | The first that is not hidden; `At(n)` from 0; `Name(..)` whatever the case |
| `header` | `Header::First` | The first row with something in it; `At(n)`, the row of this number; `Names(..)`, the first of a hundred rows that has all of these, for files with a title or an address above; `None`, every row is a row |
| `repeat_merged` | `false` | Every one of cells made one has the value of the first, instead of nothing. The sheet is gone through twice |
| `formulas` | `false` | Keeps formulas, of `.xlsx` and `.ods` |
| `limits` | [below](#limits) | |
| `csv: Csv { .. }` | found out | What is known of a text file: `encoding: Some("windows-1252".into())`, `delimiter: Some(b';')`, `quote`, `escape`, `country` (`cn`, `jp`: helps to guess an encoding from few letters), `lossy` |

How cells are read:

| In the file | You get |
| --- | --- |
| A number | `Number` with its decimal text, rounded to the 15 digits a workbook vouches for, so `0.30000000000000004` is `0.3`. Whole numbers up to 2^53 stay whole |
| A number whose format shows a day or a time | `Date`, `DateTime`, `Time`, or `Duration` for formats like `[h]:mm`, by the calendar of the file (from 1900 or 1904). A whole number in a format with days only is a `Date`; with hours in it, a `DateTime` even at midnight |
| A number typed as text, a text that looks like a number | What the file says: `Text` or `Number`. Nothing is guessed; see [`Habits`](#numbers-and-days-typed-as-text) |
| A formula | The value it had when the file was saved; `Empty` if no program ever reckoned it: with `formulas` you can tell |
| `#N/A`, `#REF!` | `Error` |
| Anything in a CSV file or a web page | `Text`, as it stands there |

How a CSV file is understood, where nothing was said:

| Question | Answer |
| --- | --- |
| Encoding | Its byte order mark, else UTF-8 if all of it is, else UTF-16 by its zeros, else the likeliest of the encodings browsers know. GBK is reported as `gb18030`, which contains it |
| Delimiter | Of `,` `;` tab and the vertical bar, the one that gives the first hundred rows the same length with cells that look like cells. A first line `sep=;` decides it and is no row |
| Quotes | `"` counts only at the beginning of a cell; inside, `""` is one. Text behind the closing quote belongs to the cell |
| A quote that is never closed | An error with its line, instead of the rest of the file in one cell |
| Bytes that are nothing in the encoding | An error with its line; U+FFFD instead with `lossy` |

With `formats`: of `.xls` (Excel 5 to 2003) the workbook is held in memory; a web page has one sheet for each table, `Table 1` and so on; formulas and pictures are not read, those of `.ods` excepted.

### Numbers and days typed as text

`1.234` is a thousand and more in Germany and one and a bit in China. No file says which, so you do, or you look at what the cells show and ask where they do not:

```rust
use office::{Habits, Order};

let seen = Habits::seen(["1.234", "12,5 €", "13.02.2026"]);
assert_eq!((seen.decimal, seen.order), (Some(','), Some(Order::DayFirst)));
let habits = Habits { decimal: ',', order: Order::DayFirst, last_year: 2049 };
assert_eq!(habits.number("1.234,50-").as_deref(), Some("-1234.50"));
assert_eq!(habits.amount("€ 12,50"), Some(("12.50".into(), "€".into())));
assert_eq!(habits.date("31.12.26"), Some(jiff::civil::date(2026, 12, 31)));
assert_eq!(habits.number("12.5"), None); // no separator stands there
```

`number`, `amount`, `date` and `date_time` give `None` for what does not fit. Understood are separators between thousands (also a space, `'`, and two digits as in India), a minus behind or in brackets, the digits of Arabic, Persian and Hindi and the full-width ones of East Asia, days with the year first (`2026-03-05`, `20260305`, `2026年3月5日`) whatever the `order`, English names of months, `08:30`, `8:30 PM`. `last_year` is the last that two digits can mean. `Seen` has `None` where nothing or both was seen.

## Write a table

```rust
use office::{Column, Total, Value, WorkbookOptions, Writer};

let mut table = Writer::workbook(Vec::new(), &WorkbookOptions::default())?;
table.sheet("Orders", vec![
    Column::new("Number"),
    Column::new("Total").currency().total(Total::Sum),
    Column::new("Due"),
    Column::new("Status").choices(["open", "paid"]),
])?;
table.row([
    Value::Text("00123"),
    Value::Money(125_050, "EUR"),
    Value::Date(jiff::civil::date(2026, 12, 31)),
    Value::Text("open"),
])?;
let file: Vec<u8> = table.finish()?;
# assert!(file.starts_with(b"PK"));
# Ok::<(), office::Error>(())
```

`Writer::csv(out, &CsvOptions::default())?` writes the same as CSV, by the same calls: `sheet` once, of which only the columns count and become the first line, then the rows. The file begins with the mark that tells Excel it is UTF-8. Both give a `Writer<W>`; `out` is any `W: Write`, written from the beginning to the end, and `finish()` gives it back. Nothing is complete before `finish()`. Notes, links, merged cells and pictures of a sheet stay in memory until it ends.

| `Value` | In a workbook | In a CSV file |
| --- | --- | --- |
| `Text("…")` | Text, never a formula | The text; `'` in front if it begins like a formula (`guard`) |
| `Number("12.50")`, `Int(7)` | A number; as text if it has more than 15 digits that count | The digits |
| `Money(1250, "EUR")` | The number 12.50, with the decimals of its currency (ISO 4217) | `12.50` |
| `Date`, `DateTime`, `Time`, `Duration` | A real day or time; days before 1900 as text | `2026-03-05`, `2026-03-05 08:30:00`, `08:30:00`, `36:10:00` |
| `Bool` | True or false | `true`, `false` |
| `Link(text, address)` | A link, for `http`, `https` and `mailto` | The text |
| `Empty` | Nothing | Nothing |
| `Picture(&bytes)` | A PNG, JPEG or GIF as large as fits the cell | Nothing |
| `Formula("B2*C2", &value)` | The formula, in English and with commas, and what it comes to. `next_row()` tells the number of the row. Never put somebody else's text into one | The value |
| `Styled(&value, &style)`, `Noted(&value, "…")`, `Over(&value, rows, columns)` | The value looking otherwise; with a note to point at; in a cell that covers so many rows and columns, which have to be left empty | The value |

A row with a value that cannot be written gives an error and is left out whole; the next can be written. `row_with(&RowOptions { style, level, hidden, height }, values)` says something of a whole row; rows of one `level` (1 to 7) can be folded away together.

| `Column::new("Name")` and then | |
| --- | --- |
| `decimals(2)`, `currency()` | Separators and so many decimals; the code of the currency behind amounts |
| `format("0.0%")` | Any number format of Excel; `"@"` keeps what people type as text, `"[$€-407] #,##0.00;[Red]-[$€-407] #,##0.00"` has a sign in front and red for less than nothing |
| `width(20.0)`, `wrap()`, `hidden()`, `level(1)` | Without a width, as wide as its longest text among the first thousand rows, from 8 to 60 digits |
| `style(Style { .. })` | How its cells look |
| `under("January")` | A name above it that it shares with its neighbours |
| `total(Total::Sum)` | Below the last row, a formula with its value that counts what a filter leaves: `Sum`, `Average`, `Count`, `Least`, `Most`. Amounts have to be in one currency |
| `when(When::Above("500".into()), style)` | Cells that stand out, looked at again when something changes: `Above`, `Below`, `Is`, `Contains`, `Empty`, `Twice`, `Formula` |
| `bars(0x9BC2E6)`, `shades(least, most)` | Bars behind the numbers; colours from the smallest to the largest |
| `choices([…])`, `check(Check::Whole { least: Some(1), most: None })` | What people may type: a list, or `Whole`, `Number`, `Day`, `Length`, `Unique`, `Formula` |
| `help("…")`, `refusal("…")`, `input()` | What is said while somebody types and when it is refused; open though the sheet is protected |

A `Formula` of a `When` or a `Check` is the same for each row, with `{row}` for its number: `C{row}>=B{row}`. A `Style` has `bold`, `italic`, `underline`, `strike`, `size`, `color`, `fill`, `align`, `middle`, `wrap`, `border` (`Above`, `Around`) and `format`; what it does not say stays: a cell over its row, a row over its column.

More of the sheet is said by `SheetOptions` in place of its name:

```rust
use office::{Chart, ChartKind, Column, Print, SheetOptions, Style, Value, Writer};

# let mut table = Writer::workbook(Vec::new(), &Default::default())?;
table.sheet(
    SheetOptions {
        titles: vec!["Sales by month".into(), "all branches, 2026".into()],
        total: "Total".into(),
        when: vec![("B{row}<0".into(), Style { color: Some(0xC00000), ..Style::default() })],
        charts: vec![Chart { kind: ChartKind::Lines, labels: 0, values: vec![1], ..Chart::default() }],
        print: Print { landscape: true, one_wide: true, footer: "&C&P / &N".into(), ..Print::default() },
        ..SheetOptions::from("Sales")
    },
    vec![Column::new("Month"), Column::new("Amount").decimals(0)],
)?;
let late = Style { fill: Some(0xFFE0E0), ..Style::default() };
table.row([Value::Text("January"), Value::Styled(&Value::Noted(&Value::Int(1200), "estimated"), &late)])?;
# table.finish()?;
# Ok::<(), office::Error>(())
```

| `SheetOptions` | Default | |
| --- | --- | --- |
| `name` | | 1 to 31 characters, none of them `[ ] : * ? / \`, no `'` at its ends, there once whatever the case |
| `titles`, `header` | none, bold | Lines above the names of the columns, the first in large letters; how the names look |
| `freeze`, `freeze_columns`, `filter` | `true`, 0, `true` | The names, and so many columns, stay in sight; they have filters |
| `table` | `false` | A table of Excel: striped, and it grows when people write below it. Every column needs a name of its own |
| `total` | none | What stands in front of the totals |
| `when` | none | Rows that stand out, by a formula |
| `charts` | none | `Chart { kind, title, labels, values, stacked, at, size }` of its columns: `Columns`, `Bars`, `Lines`, `Areas`, `Pie`; right of the rows if `at` does not say where |
| `protect`, `password` | `false`, none | People can change only the columns with `input()`. It keeps them from slips, not from wanting to |
| `hidden`, `right_to_left`, `summary_above` | `false` | Out of sight; for Arabic and Hebrew; rows folded away belong to the one above |
| `print: Print { .. }` | | `paper` (`A3`, `A4`, `A5`, `Letter`, `Legal`), `landscape`, `one_wide` (all columns on one page), `repeat: true` (the names on every page), `header` and `footer` in Excel's codes: `&L` `&C` `&R` left, middle, right, `&P` page, `&N` pages, `&D` day, `&&` an `&` |

| Options of the file | Default | |
| --- | --- | --- |
| `WorkbookOptions` | | `level: 3` (how hard it is packed, 1 to 9: more takes twice as long for a twentieth less); `local_dates: false` (days as each reader's country writes them, else `2026-03-05`); `title`, `creator`, `created` for its properties |
| `CsvOptions` | | `delimiter: b','`, `decimal: b'.'` (Excel in most of Europe wants `;` and `,`), `encoding: "utf-8"`, `mark: true`, `guard: true`, `quote_all: false` |

Sheets with `choices` have them in a hidden sheet `_choices`. What the `guard` puts in front is seen by programs that read the file: switch it off for those, never for people. OWASP warns that Excel may take it off when a CSV file is saved again; a workbook has no such trouble.

## Change a workbook

```rust
use office::{Edit, Style, Value};

# let mut book = office::Writer::workbook(Vec::new(), &Default::default())?;
# book.sheet("Offer", vec![office::Column::new("Article"), office::Column::new("Price")])?;
# book.row(["Bolt", "cheap"])?;
# let file = book.finish()?;
let mut book = Edit::open(file, 256 << 20)?; // bytes it may have unpacked
book.set("Offer", 3, 1, Value::Money(1250, "EUR"))?;
let red = Style { fill: Some(0xFFC7CE), ..Style::default() };
book.mark("Offer", 2, 1, &red, Some("\"cheap\" is no number"))?;
let file: Vec<u8> = book.save(Vec::new())?;
# Ok::<(), office::Error>(())
```

For filling in the sheet a customer sent, and for giving a file that could not be read back with what is wrong at each cell. `.xlsx` and `.xltx`, with macros or without. Everything that is not named stays as it was, known here or not. `set` keeps the look of the cell; `mark` leaves its value alone; a note takes the place of the one that was there. Formulas are reckoned when Excel opens the file; until then those that depend on a changed cell show what they did. Refused are cells that lie under others (`covered`), names of the columns of Excel tables (`header`) and parts of formulas that fill several cells (`array`). An Excel table does not grow by itself, and a digital signature of the file no longer fits.

## Fill in a template

People write marks into their own file. A mark may be formatted like any text: what is filled in looks like its first character.

| Mark | What it does |
| --- | --- |
| `{{customer}}` | The text of the field. `{{customer.city}}` is a field of a record |
| `{{total.number}}` | In Excel, alone in its cell: the value itself, a number or a day that formulas can use. It looks as the cell is formatted; a day in a cell without a format gets the short one of the reader's country. If `total` is a record with a field `number`, that field is meant |
| `{{#lines}}` … `{{/lines}}` | Repeats what is between, once for each row of the list |
| `{{?note}}` … `{{/note}}` | Keeps what is between only if the field has something in it |
| `{{^note}}` … `{{/note}}` | Keeps it only if it has nothing |
| `{{?status=paid}}` … `{{/status}}`, `{{^status=paid}}` … | Keeps it only if the text of the field is this one, or is not |
| `{{image:photo}}`, `{{image:photo 30mm}}`, `{{image:photo 30mm x 20mm}}` | A picture (PNG, JPEG or GIF), so wide, or at most so wide and high; never distorted. Without a size: in Word the size of the picture, at most the width of the page; in Excel as large as fits the cell |

What is repeated or kept depends on where the two marks stand:

| Both marks stand | What is between |
| --- | --- |
| In one paragraph, or one cell of a sheet | The text |
| In different cells of one table row or sheet row | The whole row |
| In different rows of one table or sheet | These rows, whole |
| In different paragraphs of one text or cell | The paragraphs and tables from one to the other, whole |
| Anywhere else | A problem: `crossed` |

A row or a paragraph that holds only such a mark goes away, so marks may stand on lines of their own.

A name is looked for in the innermost list first, then outwards. A field has nothing in it if it is not there, is empty, is a list without rows, or its value is `Value::Bool(false)`. Colons, slashes, question marks and hashes of Chinese keyboards (`：` `／` `？` `＃`) count as well. `Words` replaces `image` and `number` by words of another language.

```rust
use office::{Data, List, Record, Template, TemplateOptions, Value};

# let mut book = office::Writer::workbook(Vec::new(), &Default::default())?;
# book.sheet("S", vec![office::Column::new("{{customer}}"), office::Column::new("")])?;
# book.row(["{{#lines}}{{item}}", "{{price.number}}{{/lines}}"])?;
# let file = book.finish()?;
let template = Template::open(&file, &TemplateOptions::default())?;
assert!(template.problems().is_empty());

let mut lines = List::new(["item", "price"]);
lines.push([Data::from("Bolt"), Data::Value("€ 1.20".into(), Value::Number("1.20"))]);
lines.push([Data::from("Nut"), Data::Value("€ 0.35".into(), Value::Number("0.35"))]);
let mut order = Record::new();
order.set("customer", "Ann & Co").set("lines", lines);
let filled: Vec<u8> = template.fill(&order, Vec::new())?;
# let mut back = office::Reader::open(std::io::Cursor::new(filled), &Default::default())?;
# assert_eq!(back.header(), ["Ann & Co"]);
# back.next()?;
# assert_eq!(back.next()?.map(|r| r.get(1).text().into_owned()).as_deref(), Some("0.35"));
# Ok::<(), office::Error>(())
```

Every sort of data. Lists may hold lists, and records records:

```rust
use office::{Data, List, Record, Value};

let photo: Vec<u8> = Vec::new(); // the bytes of a PNG, JPEG or GIF
let mut customer = Record::new();
customer.set("name", "Ann").set("city", "Köln");
let mut serials = List::new(["serial"]);
serials.push(["A1"]);
serials.push(["A2"]);
let mut lines = List::new(["item", "serials"]);
lines.push([Data::from("Bolt"), serials.into()]);
let mut order = Record::new();
order
    .set("customer", customer)                      // {{customer.city}}
    .set("lines", lines)                            // {{#lines}}{{item}}{{#serials}}{{serial}}{{/serials}}{{/lines}}
    .set("photo", Data::Picture(photo.into()))      // {{image:photo}}
    .set("urgent", true)                            // {{?urgent}}…{{/urgent}}
    .set("note", None::<String>)                    // nothing
    .set("due", Data::Value("5 March".into(), Value::Date(jiff::civil::date(2026, 3, 5))));
```

A `Data::Value` is a text for `{{due}}` and the value, of the same `Value` as above, for `{{due.number}}`: the program writes the text in the language of its reader. In `List::push`, fields left out at the end hold nothing, and more than there are names are not taken.

Keep an opened `Template` and fill it as often as you like, from several threads at once: everything that can be prepared is, and parts without a mark are copied as they are packed. `Template::size()` says how many bytes it takes, for a cache.

`Template::problems()` lists all that is wrong with the marks, in the order of the file: `fault` (its `code()` is in the table below), `mark` (as it stands there) and `place`, which `to_string()` puts in words and `Place` in numbers: `Paragraph { part, number }`, `Table { part, table, row, column }`, `Cell { sheet, row, column }` or `Margin { sheet }` (what is printed above and below). All count from 1, only the `column` of a sheet from 0, as in `Row::get`. A `Part` is the `Document`, a `Header`, a `Footer`, the `Footnotes` or the `Endnotes`. A template with problems is not filled.

`Template::fields()` gives the fields that are asked for, so that only these need be looked up: each an `Asked` with the fields `name` (as the mark has it, `customer.city` or `item`, without `.number`), `sort` (`Sort::Flag` where only `{{?}}` without a text asks for it, `Text`, `Value`, `Picture`, `List`) and `within`, the names of the lists that are repeated around it, the outermost first.

`Template::check(&fields)` finds marks for fields that you do not have; it does not say again what `problems()` says, and works on a template with problems too. A field is a `Field::Text`, `Value` (a text with a value behind it), `Picture`, `Record(Fields)` or `List(Fields)`:

```rust
use office::{Fault, Field, Fields};

# let mut book = office::Writer::workbook(Vec::new(), &Default::default())?;
# book.sheet("S", vec![office::Column::new("{{custmer}}"), office::Column::new("{{item}}")])?;
# let template = office::Template::open(&book.finish()?, &Default::default())?;
let fields = Fields::new()
    .with("customer", Field::Text)
    .with("lines", Field::List(Fields::new().with("item", Field::Text).with("price", Field::Value)));
let problems = template.check(&fields);
assert_eq!(problems[0].fault, Fault::Unknown);
assert_eq!(problems[0].to_string(), "unknown: {{custmer}} in S!A1");
assert_eq!(problems[1].fault, Fault::Outside);
# Ok::<(), office::Error>(())
```

| Problem | Meaning |
| --- | --- |
| `unfinished` | `{{` without `}}`, or a mark that is none |
| `not_closed`, `not_opened` | A `{{#…}}`, `{{?…}}` or `{{^…}}` without its end, or an end without its beginning |
| `crossed` | The two marks stand where nothing whole is between them |
| `too_deep` | Sections in sections, more than 32 deep |
| `misplaced` | A mark that cannot stand there: in a formula, a picture beside other text in Excel, anything in the header of an Excel table, a section around a whole Excel table; by `check` also `.number` in Word or beside other text |
| `revision`, `comment` | Changes nobody accepted yet, or a comment: they would end up in the filled file |
| `unknown` | `check`: no such field |
| `outside` | `check`: a field of a list, outside its `{{#…}}` |
| `wrong_sort` | `check`: `#` on what is no list, `image:` on what is no picture, a list or a picture as text |

What happens to the rest of a file:

- **Word**: marks are found in text, tables, headers, footers, footnotes, endnotes and text boxes. A line feed in a text becomes a line break, a tab a tab; characters that XML cannot hold are left out. A picture is at most as wide as its page or table cell. Tables of contents and page numbers are renewed by Word, not here.
- **Excel**: marks are found in cells and in what is printed above and below the pages. What is filled in is text, never a formula. When rows are repeated or left out, everything below moves, and formulas, merged cells, conditional formats, validations, links, named ranges, print areas, tables, comments, charts and pictures follow. A picture or chart over a repeated row stays once.
- **Formulas**: a range around a repeated row grows with it. In functions that add up or count, also a single cell means all its copies: `=SUM(D5)` adds up all lines, and only the lines, even if sums of groups stand between them. Without any line they are given an empty cell, the last of the column: `=SUM(D1048576)`, so a sum is 0; elsewhere a cell that is gone is `#REF!`, as in Excel. A formula in a repeated row means the cells of its own copy. Formulas are reckoned when the file is opened: until then they have no value, and a program that only reads values finds none.
- **An Excel table** cannot be without a row: without any line, an empty one stays.
- **Refused** when opened: files with macros (`wrong_kind`); linked files, embedded objects, data connections, and fields of Word that fetch something or start a program (`refused`). The numbers behind a chart in Word may stay embedded. The name of the Word template a document was once made from is removed.
- A `.dotx` becomes a `.docx`, a `.xltx` a `.xlsx`: `Template::kind()` says which.
- The way up that a camera notes in a JPEG is not looked at.

## The text of a document

```rust
use office::document::{Block, Document, DocumentOptions, Role};

fn headings(file: &[u8]) -> Result<Vec<String>, office::Error> {
    let document = Document::read(file, &DocumentOptions::default())?;
    println!("{}", document.markdown()); // or text()
    let headings = document.blocks.iter().filter_map(|block| match block {
        Block::Paragraph(p) if matches!(p.role, Role::Heading(_)) => Some(format!("{} {}", p.label, p.text)),
        _ => None,
    });
    Ok(headings.collect())
}
# assert!(headings(b"%PDF").is_err());
```

`text()` is for a search index: a paragraph a line, cells apart by tabs. `markdown()` is for people and language models: headings, lists, tables, links, bold, notes; a short text in a cell that covers several stands in each of them.

| `Document` | |
| --- | --- |
| `blocks` | `Paragraph`, `Table`, and for presentations `Slide { number, hidden }` before what is on it and `Speaker` with the notes behind |
| `headers`, `footers` | What stands above and below the pages, each once |
| `notes` | Foot- and endnotes, in the order they are referred to |
| `comments` | Each with `author`, `at`, `text`, `about` (the text it is about), `answers` (another), `done` |
| `changes` | Tracked changes nobody accepted yet: `deleted` or put in, `author`, `at`, `text` |
| `images` | Each with `name` (what people wrote about it) and `extension`; `bytes` if `DocumentOptions { pictures: true, .. }` |
| `title`, `creator`, `created`, `changed`, `kind`, `hidden` | From its properties; whether some text is hidden, which is left out |

A `Paragraph` has a `role` (`Text`, `Title`, `Heading(1..=9)`, `Item(depth)`, `Contents` for a line of a table of contents, which `text` and `markdown` leave out), its `label` (the number or sign Word shows in front: `2.1`, `(a)`, `第三条`, `•`), `text`, and `marks` over parts of the text: `Bold`, `Italic`, `Struck`, `Link`, `Note`, `Image`. A `TableCell` has the `column` it begins in and how many `columns` and `rows` it covers.

The text is as if all tracked changes were accepted, or with `original: true` as before them. Fields show what they showed when the file was saved. Words in text boxes and in drawings of boxes and arrows stand behind the paragraph they are fixed to; formulas are written in one line, `(a+b)/2`; ticked boxes are `☒` and `☐`. Not read are the numbers behind charts, comments on slides, and files within the file. Lists in rare scripts count in digits.

## Passwords

```rust
# let mut book = office::Writer::workbook(Vec::new(), &Default::default())?;
# book.sheet("S", vec![office::Column::new("a")])?;
# let file = book.finish()?;
let random = [7; 144]; // from the random source of the system, new for each file
let locked = office::lock(&file, "secret", &random)?;
assert_eq!(office::unlock(&locked, "secret")?, file);
assert!(matches!(office::unlock(&locked, "guess"), Err(office::Error::Password)));
# Ok::<(), office::Error>(())
```

For Word, Excel and PowerPoint files since 2007. `lock` does what Office does: AES with 256 bits, and a password hashed 100000 times, which takes a twentieth of a second, here as for who guesses. The locks of `.xls`, `.doc` and OpenDocument are others and not opened.

## Tell what a file is

```rust
use office::{Kind, kind};

let kind = kind(std::io::Cursor::new(b"%PDF-1.7"))?;
assert_eq!(kind, Kind::Other);
assert!(Kind::Xlsm.has_macros());
assert_eq!(Kind::Docx.extension(), "docx");
# Ok::<(), office::Error>(())
```

Word, Excel and PowerPoint in all their forms, with macros even if the file calls itself something else, those of 1997 to 2003, OpenDocument, `Html` and `SpreadsheetXml` (the XML of Excel 2003), which often call themselves `.xls`, `Locked` (under a password), `Zip` and `Other`. `media_type()` gives the type for the web, `is_old()` whether it is of 1997 to 2003. At most the directory and three small parts of an archive are read.

## Errors

`Error::code()` never changes once published, `to_string()` adds where. The variants are called as the codes are: `bad_text` is `Error::BadText { line }`.

| Code | Holds | When | What to do |
| --- | --- | --- | --- |
| `io` | `(std::io::Error)` | Reading or writing the bytes failed | Try again, as for any file |
| `wrong_kind` | `(Kind)` | A whole file of a kind not read here | Ask for another file, say which it was |
| `damaged` | `{ part }` | Cut off, changed, or not what it says | Ask for the file again |
| `password` | | The password does not open the file | Ask again |
| `too_large` | `(Limit)` | More than a [limit](#limits): `parts`, `unpacked`, `texts`, `cell`, `rows`, `columns`, `repeats`, `depth` (elements within one another), `pictures`, `turns` (of a password), `output` | Refuse the file, or raise that limit |
| `bad_text` | `{ line }` | A CSV file has bytes that are nothing in its encoding | Show the line |
| `open_quote` | `{ line }` | A CSV file has a quote that is never closed | Show the line |
| `unknown_encoding` | `(String)` | No such encoding, or one that cannot be written | Fix the call |
| `no_sheet`, `no_header` | | No sheet of that name or number, or none that people see; no row that could be the header | Show `sheets()` |
| `bad_name` | `(String)` | A name no sheet can have, or one there is already; in an Excel table, a column without one or with that of another | Choose another |
| `bad_value` | `{ row, column, wrong }` | A value that cannot be written, or something said of a column (then `row` is 0): `number` (no decimal), `currency` (no code, or two in one total), `long`, `character` (not in the encoding), `columns` (more than there are), `covered` (one cell over another that is not empty, or in an Excel table), `picture`, `styles` (more than 64000 looks), `header`, `array` | Fix the value |
| `refused` | `{ part }` | A template that brings in something from outside | Ask for a file without |
| `bad_template` | `(Box<Problem>)` | `fill` on a template with problems; the first | Show `problems()` |
| `bad_data` | `{ mark }` | What is filled in does not fit its mark: a picture that is none, a list as text | Fix the data |

## Limits

A file from outside may say anything of itself: limits count what really comes out of it. Without others in the options:

| Limit | Usual |
| --- | --- |
| `ReadOptions { limits: Limits { rows, columns, .. } }`: rows with something in them, the header and what is above it not counted; columns | 1048576; 16384 |
| `cell`: bytes of one cell | 1 MiB |
| `texts`: the texts a workbook keeps in one place, which stay in memory while it is read | 128 MiB |
| `unpacked`: all parts that are read, unpacked; `pictures`: those of a sheet | 2 GiB; 256 MiB |
| Cells filled in by `repeat_merged` | 16 times the `rows` |
| `DocumentOptions { unpacked, .. }`; elements within one another | 256 MiB; 200 |
| Parts of an archive; its size unpacked, for `kind` | 10000; 1 GiB, and 200 times its size |
| `TemplateOptions { unpacked, repeats, output }`: a template unpacked; repeats in one filling; bytes written, unpacked | 256 MiB; 1000000; 1 GiB |

Measured on one core of a laptop (Intel Core i5-12450H, 100000 rows of 10 columns: 4 texts, 4 amounts, a day, a yes or no), and with a million rows ten times as long in the same memory:

| | Time | Memory at most |
| --- | --- | --- |
| Read `.xlsx`, 6 MB | 0.10 s | 4 MB, and the shared texts of the file |
| Write `.xlsx` | 0.19 s | 5 MB |
| Read `.csv`, 15 MB; write it | 0.02 s; 0.04 s | 4 MB |
| Read 60000 such rows of `.xls`, of `.ods` | 0.07 s; 0.27 s | Twice the file, which has 11 MB; 7 MB |
| Mark 1000 cells of those 100000 rows (`Edit`) | 0.27 s | 150 MB |
| Open a template of two sheets or two pages | 0.0005 s | about its size |
| Fill in a Word quote of 5 lines; of 5000 lines | 0.001 s; 0.011 s | 1 MB, and the data |
| Fill in an Excel sheet with 100000 lines of 6 cells | 0.26 s | 1 MB, and the data |
| Text of a Word file of 3000 paragraphs and a table of 5000 cells | 0.007 s | 9 MB |
| Lock and unlock 7 MB | 0.07 s | 30 MB |

## What was tried

- **Written workbooks**: Microsoft's own validator (Open XML SDK 3, for Microsoft 365) finds nothing wrong in files with one of everything; openpyxl and LibreOffice 26.2.6 read what was written, and the pages LibreOffice makes of them were looked at.
- **Read workbooks**: the test files of Apache POI and calamine, cell by cell with formulas and merged cells: 422 `.xlsx` and `.xlsm` against openpyxl, 438 `.xls` against xlrd (1.1 and 2.2 million cells; what differs, some hundred cells, was looked at: times on no day, sheets of macros, links to other files), `.xlsb` and 73 `.ods` against LibreOffice. Two of Excel 3 and 4 are not read.
- **CSV**: 29 files in 25 encodings against Python; what stands between the columns of 97 real files (the survey of the Pollock benchmark): 95 as said there, clevercsv 96, DuckDB 93.
- **Changed workbooks**: 339 of the files of POI, five cells each, a note and a look: the validator finds nothing new but where the file was broken before, and openpyxl finds all else as it was.
- **Text**: 120 Word files against mammoth and LibreOffice, 87 presentations against python-pptx: every letter those find is there; what LibreOffice shows besides was deleted while changes were tracked.
- **Passwords**: what is locked here msoffcrypto-tool opens and finds whole, and the other way round; what says how a file is locked is byte for byte what Office writes.
- **Templates**: filled in and looked at with LibreOffice, read with openpyxl and python-docx.
- **Broken files**: 1,400,000 spoilt ones made of 1,000 real ones, through everything here: no panic, 0.12 s at most. Files made to swell, sectors and references in a circle, entities, elements 300 deep: refused.

**Never tried**: Microsoft Office itself, on any system, WPS Office and Google Sheets; Windows, macOS and `aarch64`; how a screen reader finds its way in what is written; `.xls` with letters of East Asia before Excel 97; OpenDocument sheets by other programs than LibreOffice.

## Why not other libraries

| For | Looked at | Why not |
| --- | --- | --- |
| Reading workbooks | calamine 0.40 | Three times slower on the same `.xlsx`; no bound on what a hostile file unpacks to, does not tell hidden rows and columns |
| Writing `.xlsx` | rust_xlsxwriter 0.107 | Knows more of Excel, such as sparklines and more charts; three times slower with constant memory, and needs temporary files and all sheets until the end |
| CSV | csv 1.4 | As fast; finds out neither encoding nor delimiter, counts no rows people would count |
| Encodings | chardetng 1.0, encoding_rs 0.8 | Used |
| Text of documents | undoc 0.30, office_oxide 0.1, docx-rs 0.4 | Give only finished Markdown, or no foot- and endnotes; nothing of tracked changes or what a comment is about |
| Word templates | docx-templating 1.0, docx-templater 0.1 | Good at text and rows; no pictures |
| | docx-handlebars 0.3 | People must type a program (Handlebars) into their file; no bound on what a file unpacks to |
| | docxtpl-rs 1.3, docxtplrs 0.3 | LGPL; the marks are a programming language (Jinja) |
| Excel templates | xlsx-handlebars 0.2, doc-template-engine 0.1 | When rows are repeated, conditional formats and validations stay behind |
| Passwords | aes 0.9, sha2 0.11 | Used |

## Licence

Apache-2.0
