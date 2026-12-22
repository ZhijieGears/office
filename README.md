# office

Excel, CSV and Word files for programs written in Rust:

- **Tables**: reads `.xlsx` and `.csv` row by row, and writes them row by row, in a few megabytes of memory however many rows there are.
- **Templates**: fills in Word and Excel files that people made themselves and marked with `{{field}}`; the result is again a Word or Excel file that looks as they made it.
- **Kinds**: tells what an Office file is by what is in it, not by its name.

Everything is a plain function: no thread is started, no file is opened, no clock is read, nothing is kept between calls. The same input gives the same bytes. There is no `unsafe` code in this crate.

What it does **not** do: reckon formulas, turn files into PDF or HTML, read the formats of 1997 to 2003 (`.xls`, `.doc`) or OpenDocument, open files under a password, run macros, read a Word document as text, fill in PowerPoint files, guess which column means what.

```toml
[dependencies]
office = { git = "https://github.com/ZhijieGears/office", tag = "v0.1.0" }
```

## Read a table

```rust
use office::{Cell, ReadOptions, Reader};

let file = std::io::Cursor::new("name;born\nAnn;1990-05-01\n\nBob;\n");
let mut table = Reader::open(file, &ReadOptions::default())?;
assert_eq!(table.header(), ["name", "born"]);
let name = table.column("name").unwrap_or(0);
let mut seen = Vec::new();
while let Some(row) = table.next()? {
    if let Cell::Text(text) = row.get(name) {
        seen.push(format!("{}: {text}", row.number()));
    }
}
assert_eq!(seen, ["2: Ann", "4: Bob"]);
# Ok::<(), office::Error>(())
```

`Reader::open` takes anything that is `Read + Seek` and finds out itself whether it is a workbook or a text file. Give it a `File` or a `Cursor`, not a `BufReader`: it has buffers of its own.

| Function | Gives |
| --- | --- |
| `Reader::open(file, &options)` | The table, with its header read |
| `next()` | The next row that has something in it, or `None` |
| `header()`, `column(name)` | The names of the columns, trimmed; the place of one |
| `sheets()`, `current()`, `sheet(pick, header)` | The sheets there are; which one is being read; goes to another, or to the beginning again |
| `source()` | `Workbook`, or `Csv` with its encoding and delimiter |
| `merged()` | Cells made one, once all rows are read |

A `Row` has `number()` (what a spreadsheet shows at its side; empty rows count), `line()` (where it begins in a CSV file), `is_hidden()`, `len()`, `get(column)`, `iter()` and `format(column)` (the number format, for example `0.00%` or `00000`).

`ReadOptions` says which sheet (the first that is not hidden), which row is the header (the first with something in it; a row by its number; none), the limits, and for CSV what is known of it: `encoding`, `delimiter`, `quote`, `escape`, `country` (`cn`, `jp`: helps to guess an encoding from few letters), `lossy`.

How cells are read:

| In the file | You get |
| --- | --- |
| A number | `Number` with its decimal text, rounded to the 15 digits a workbook vouches for, so `0.30000000000000004` is `0.3`. Whole numbers up to 2^53 stay whole |
| A number whose format shows a day or a time | `Date`, `DateTime`, `Time`, or `Duration` for formats like `[h]:mm`. A whole number in a format with days only is a `Date`; with hours in it, a `DateTime` even at midnight |
| A number typed as text, a text that looks like a number | What the file says: `Text` or `Number`. Nothing is guessed |
| A formula | The value it had when the file was saved; `Empty` if no program ever reckoned it |
| `#N/A`, `#REF!` | `Error` |
| Cells made one | The value is in the first, the others are empty |
| Anything in a CSV file | `Text`, exactly as it stands there |

How a CSV file is understood, where nothing was said:

| Question | Answer |
| --- | --- |
| Encoding | Its byte order mark, else UTF-8 if all of it is, else UTF-16 by its zeros, else the likeliest of the encodings browsers know. GBK is reported as `gb18030`, which contains it |
| Delimiter | Of `,` `;` tab and the vertical bar, the one that gives the first hundred rows the same length with cells that look like cells. A first line `sep=;` decides it and is no row |
| Quotes | `"` counts only at the beginning of a cell; inside, `""` is one. Text behind the closing quote belongs to the cell |
| A quote that is never closed | An error with its line, instead of the rest of the file in one cell |
| Bytes that are nothing in the encoding | An error with its line; U+FFFD instead with `lossy` |

## Write a table

```rust
use office::{Column, Value, WorkbookOptions, Writer};

let mut table = Writer::workbook(Vec::new(), &WorkbookOptions::default())?;
table.sheet("Orders", vec![
    Column::new("Number"),
    Column::new("Total").currency(),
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

`Writer::csv(out, &CsvOptions::default())` writes the same rows as CSV. `out` is any `Write`; it is written from the beginning to the end and need not be a file. Nothing is complete before `finish()`.

| `Value` | In a workbook | In a CSV file |
| --- | --- | --- |
| `Text("…")` | Text, never a formula | The text; `'` in front if it begins with `=` `+` `-` `@`, a tab or a return (`guard`) |
| `Number("12.50")`, `Int(7)` | A number; as text if it has more than 15 digits that count | The digits |
| `Money(1250, "EUR")` | The number 12.50, with the decimals of its currency (ISO 4217) | `12.50` |
| `Date`, `DateTime`, `Time`, `Duration` | A real day or time; days before 1900 as text | `2026-03-05`, `2026-03-05 08:30:00`, `08:30:00`, `36:10:00` |
| `Bool` | True or false | `true`, `false` |
| `Link(text, address)` | A link, for `http`, `https` and `mailto` | The text |
| `Empty` | Nothing | Nothing |

A `Column` can have `decimals(2)`, `currency()` (shows the code behind the amount), `format("dd/mm/yyyy")` (`"@"` keeps what people type as text), `width(20.0)`, `wrap()` and `choices([…])` (a list to choose from, for sheets people fill in). Without `width`, it is as wide as its longest text among the first thousand rows, from 8 to 60 digits. The header is bold, stays in sight and has filters; `WorkbookOptions` turns that off.

A row with a value that cannot be written gives an error and is left out whole; the next can be written.

## Fill in a template

People write marks into their own file. A mark may be formatted like any text: what is filled in looks like its first character.

| Mark | What it does |
| --- | --- |
| `{{customer}}` | The text of the field. `{{customer.city}}` is a field of a record |
| `{{total.number}}` | In Excel, alone in its cell: the value itself, a number or a day that formulas can use. It looks as the cell is formatted; a day in a cell without a format gets the short one of the reader's country. If `total` is a record with a field `number`, that field is meant |
| `{{#lines}}` … `{{/lines}}` | Repeats what is between, once for each row of the list |
| `{{?note}}` … `{{/note}}` | Keeps what is between only if the field has something in it |
| `{{^note}}` … `{{/note}}` | Keeps it only if it has nothing |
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

Keep an opened `Template` and fill it as often as you like, from several threads at once: everything that can be prepared is, and parts without a mark are copied as they are packed. `Template::size()` says how many bytes it takes, for a cache.

`Template::problems()` lists all that is wrong with the marks, each with its place; a template with problems is not filled. `Template::fields()` gives the names that are asked for, so that only these need be looked up. `Template::check(&fields)` finds marks for fields that you do not have:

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
- **Formulas**: a range around a repeated row grows with it. In functions that add up or count, also a single cell means all its copies: `=SUM(D5)` adds up all lines, and only the lines, even if sums of groups stand between them. Without any line they are given an empty cell, so a sum is 0; elsewhere a cell that is gone is `#REF!`, as in Excel. A formula in a repeated row means the cells of its own copy. Formulas are reckoned when the file is opened: until then they have no value, and a program that only reads values finds none.
- **An Excel table** cannot be without a row: without any line, an empty one stays.
- **Refused** when opened: files with macros (`wrong_kind`); linked files, embedded objects, data connections, and fields of Word that fetch something or start a program (`refused`). The numbers behind a chart in Word may stay embedded. The name of the Word template a document was once made from is removed.
- A `.dotx` becomes a `.docx`, a `.xltx` a `.xlsx`: `Template::kind()` says which.
- The way up that a camera notes in a JPEG is not looked at.

## Tell what a file is

```rust
use office::{Kind, kind};

let kind = kind(std::io::Cursor::new(b"%PDF-1.7"))?;
assert_eq!(kind, Kind::Other);
assert!(Kind::Xlsm.has_macros());
assert_eq!(Kind::Docx.extension(), "docx");
# Ok::<(), office::Error>(())
```

Word, Excel and PowerPoint in all their forms, with macros even if the file calls itself something else, those of 1997 to 2003, OpenDocument, `Locked` (under a password), `Zip` and `Other`. `media_type()` gives the type for the web. At most the directory and two small parts of an archive are read.

## Errors

`Error::code()` never changes once published; the fields say where.

| Code | When | What to do |
| --- | --- | --- |
| `io` | Reading or writing the bytes failed | Try again, as for any file |
| `wrong_kind` | A whole file of a kind not read here; the `Kind` is with it | Ask for another file, say which it was |
| `damaged` | Cut off, changed, or not what it says; with the part | Ask for the file again |
| `too_large` | More than a limit; with which: `parts`, `unpacked`, `texts`, `cell`, `rows`, `columns`, `repeats`, `output` | Refuse the file, or raise that limit |
| `bad_text`, `open_quote` | A CSV file; with the line | Show the line |
| `unknown_encoding` | No such encoding, or one that cannot be written | Fix the call |
| `no_sheet`, `no_header` | No sheet of that name or number; no row that could be the header | Show `sheets()` |
| `bad_name` | A name no sheet can have, or one there is already | Choose another |
| `bad_value` | A value that cannot be written; with row, column and why: `number`, `currency`, `long`, `character`, `columns` | Fix the value |
| `refused` | A template that brings in something from outside; with the part | Ask for a file without |
| `bad_template` | `fill` on a template with problems; with the first | Show `problems()` |
| `bad_data` | What is filled in does not fit its mark: a picture that is none, a list as text; with the mark | Fix the data |

## Limits

A file from outside may say anything of itself: limits count what really comes out of it. Without others in the options:

| Limit | Usual |
| --- | --- |
| Rows with something in them; columns | 1048576; 16384 |
| One cell | 1 MiB |
| The texts a workbook keeps in one place, which stay in memory while it is read | 128 MiB |
| All parts that are read, unpacked | 2 GiB |
| Parts of an archive; its size unpacked, for `kind` | 10000; 1 GiB, and 200 times its size |
| A template unpacked; repeats in one filling; bytes written, unpacked | 256 MiB; 1000000; 1 GiB |

Measured on one core of a laptop (Intel Core i5-12450H, 100000 rows of 10 columns: 4 texts, 4 amounts, a day, a yes or no):

| | Time | Memory at most |
| --- | --- | --- |
| Read `.xlsx`, 6 MB | 0.09 s | 4 MB, and the shared texts of the file |
| Write `.xlsx` | 0.19 s | 5 MB |
| Read `.csv`, 15 MB | 0.02 s | 4 MB |
| Write `.csv` | 0.05 s | 4 MB |
| Open a template of two sheets or two pages | 0.0005 s | about its size |
| Fill in a Word quote of 5 lines; of 5000 lines | 0.001 s; 0.011 s | 1 MB, and the data |
| Fill in an Excel sheet with 100000 lines of 6 cells | 0.26 s | 1 MB, and the data |

## Why not other libraries

| For | Looked at | Why not |
| --- | --- | --- |
| Reading `.xlsx` | calamine 0.40 | Three times slower on the same files; no bound on what a hostile file unpacks to |
| Writing `.xlsx` | rust_xlsxwriter 0.107 | Three times slower with constant memory; needs temporary files and all sheets until the end |
| CSV | csv 1.4 | As fast; finds out neither encoding nor delimiter, counts no rows people would count |
| Encodings | chardetng 1.0, encoding_rs 0.8 | Used |
| Word templates | docx-templating 1.0, docx-templater 0.1 | Good at text and rows; no pictures |
| | docx-handlebars 0.3 | People must type a program (Handlebars) into their file; no bound on what a file unpacks to |
| | docxtpl-rs 1.3, docxtplrs 0.3 | LGPL; the marks are a programming language (Jinja) |
| Excel templates | xlsx-handlebars 0.2, doc-template-engine 0.1 | When rows are repeated, conditional formats and validations stay behind |
| | bloomcast-core 0.1 alpha | No pictures in sheets yet |

## Licence

Apache-2.0
