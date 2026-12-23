# Changes

## 0.2.0

New: features `formats`, `edit`, `document` and `password`; formats, rules, charts, notes and totals in what is written; `Habits`; `Kind`.

| Was | Is |
| --- | --- |
| Templates always there | Feature `template` |
| `WorkbookOptions { freeze, filter }` | `SheetOptions { freeze, filter }`, given to `sheet` in place of the name |
| `Header` is `Copy`, `Source::Workbook` | `Header` is `Clone`, `Source::Workbook(kind)` |
| `column(name)` finds the exact name | Whatever the case and the space in it |
| A web page called `.xls` read as CSV | `wrong_kind`, or read as a table with `formats` |
| `Money` of more than 15 digits written as a number that loses some | Written as text, like other long numbers |
