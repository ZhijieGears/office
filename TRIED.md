# What was tried

What the crate `office` was measured and compared with. What was never tried stands in the README.

- **Written workbooks**: Microsoft's own validator (Open XML SDK 3, for Microsoft 365) finds nothing wrong in files with one of everything; openpyxl and LibreOffice 26.2.6 read what was written, and the pages LibreOffice makes of them were looked at.
- **Read workbooks**: the test files of Apache POI and calamine, cell by cell with formulas and merged cells: 422 `.xlsx` and `.xlsm` against openpyxl, 438 `.xls` against xlrd (1.1 and 2.2 million cells; what differs, some hundred cells, was looked at: times on no day, sheets of macros, links to other files), `.xlsb` and 73 `.ods` against LibreOffice. Two of Excel 3 and 4 are not read.
- **CSV**: 29 files in 25 encodings against Python; what stands between the columns of 97 real files (the survey of the Pollock benchmark): 95 as said there, clevercsv 96, DuckDB 93.
- **Changed workbooks**: 339 of the files of POI, five cells each, a note and a look: the validator finds nothing new but where the file was broken before, and openpyxl finds all else as it was.
- **Text**: 120 Word files against mammoth and LibreOffice, 87 presentations against python-pptx: every letter those find is there; what LibreOffice shows besides was deleted while changes were tracked.
- **Passwords**: what is locked here msoffcrypto-tool opens and finds whole, and the other way round; what says how a file is locked is byte for byte what Office writes.
- **Templates**: filled in and looked at with LibreOffice, read with openpyxl and python-docx. 600 random ones with lists in lists, empty ones among them, and formulas in and around them: LibreOffice reckons in each of the 43,150 cells what was reckoned from the data.
- **Written at random**: 300 workbooks of all kinds of values, formats and totals, read back with openpyxl and LibreOffice.
- **Broken files**: 1,400,000 spoilt ones made of 1,000 real ones, through everything here: no panic, 0.12 s at most. Files made to swell, sectors and references in a circle, entities, elements 300 deep: refused.

## Time and memory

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
