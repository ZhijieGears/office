use std::io::{Read, Seek, SeekFrom};

use crate::compound::{self, Compound};
use crate::error::{Error, Limit};
use crate::package::{self, Types};
use crate::scan::Scan;
use crate::zip::{Directory, Stream};

/// What a file is, by what is in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A Word document.
    Docx,
    /// A Word document with macros.
    Docm,
    /// A template of Word.
    Dotx,
    /// A template of Word with macros.
    Dotm,
    /// An Excel workbook.
    Xlsx,
    /// An Excel workbook with macros.
    Xlsm,
    /// A template of Excel.
    Xltx,
    /// A template of Excel with macros.
    Xltm,
    /// An Excel workbook kept in binary; it may have macros.
    Xlsb,
    /// A PowerPoint presentation.
    Pptx,
    /// A PowerPoint presentation with macros.
    Pptm,
    /// A template of PowerPoint.
    Potx,
    /// A template of PowerPoint with macros.
    Potm,
    /// A PowerPoint show.
    Ppsx,
    /// A PowerPoint show with macros.
    Ppsm,
    /// A document of Word 97 to 2003.
    Doc,
    /// A workbook of Excel 5 to 2003.
    Xls,
    /// A presentation of PowerPoint 97 to 2003.
    Ppt,
    /// An OpenDocument text.
    Odt,
    /// An OpenDocument spreadsheet.
    Ods,
    /// An OpenDocument presentation.
    Odp,
    /// A web page. Many programs give out their tables as such and call them `.xls`.
    Html,
    /// A workbook in the XML of Excel 2003, mostly called `.xls` or `.xml`.
    SpreadsheetXml,
    /// An Office file under a password: which one cannot be seen.
    Locked,
    /// Another archive.
    Zip,
    /// None of these.
    Other,
}

impl Kind {
    /// How a file of this kind usually ends, without the point; empty for those that have no one ending.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Docx => "docx",
            Self::Docm => "docm",
            Self::Dotx => "dotx",
            Self::Dotm => "dotm",
            Self::Xlsx => "xlsx",
            Self::Xlsm => "xlsm",
            Self::Xltx => "xltx",
            Self::Xltm => "xltm",
            Self::Xlsb => "xlsb",
            Self::Pptx => "pptx",
            Self::Pptm => "pptm",
            Self::Potx => "potx",
            Self::Potm => "potm",
            Self::Ppsx => "ppsx",
            Self::Ppsm => "ppsm",
            Self::Doc => "doc",
            Self::Xls => "xls",
            Self::Ppt => "ppt",
            Self::Odt => "odt",
            Self::Ods => "ods",
            Self::Odp => "odp",
            Self::Html => "html",
            Self::SpreadsheetXml => "xml",
            Self::Zip => "zip",
            Self::Locked | Self::Other => "",
        }
    }

    /// Its type as mail and the web write it.
    pub fn media_type(self) -> &'static str {
        match self {
            Self::Docx => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            Self::Dotx => "application/vnd.openxmlformats-officedocument.wordprocessingml.template",
            Self::Docm => "application/vnd.ms-word.document.macroEnabled.12",
            Self::Dotm => "application/vnd.ms-word.template.macroEnabled.12",
            Self::Xlsx => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            Self::Xltx => "application/vnd.openxmlformats-officedocument.spreadsheetml.template",
            Self::Xlsm => "application/vnd.ms-excel.sheet.macroEnabled.12",
            Self::Xltm => "application/vnd.ms-excel.template.macroEnabled.12",
            Self::Xlsb => "application/vnd.ms-excel.sheet.binary.macroEnabled.12",
            Self::Pptx => {
                "application/vnd.openxmlformats-officedocument.presentationml.presentation"
            }
            Self::Potx => "application/vnd.openxmlformats-officedocument.presentationml.template",
            Self::Ppsx => "application/vnd.openxmlformats-officedocument.presentationml.slideshow",
            Self::Pptm => "application/vnd.ms-powerpoint.presentation.macroEnabled.12",
            Self::Potm => "application/vnd.ms-powerpoint.template.macroEnabled.12",
            Self::Ppsm => "application/vnd.ms-powerpoint.slideshow.macroEnabled.12",
            Self::Doc => "application/msword",
            Self::Xls => "application/vnd.ms-excel",
            Self::Ppt => "application/vnd.ms-powerpoint",
            Self::Odt => "application/vnd.oasis.opendocument.text",
            Self::Ods => "application/vnd.oasis.opendocument.spreadsheet",
            Self::Odp => "application/vnd.oasis.opendocument.presentation",
            Self::Html => "text/html",
            Self::SpreadsheetXml => "application/xml",
            Self::Zip => "application/zip",
            Self::Locked | Self::Other => "application/octet-stream",
        }
    }

    /// Whether it can have macros. Not known of the files of 1997 to 2003, which say no here: see [`Kind::is_old`].
    pub fn has_macros(self) -> bool {
        matches!(
            self,
            Self::Docm
                | Self::Dotm
                | Self::Xlsm
                | Self::Xltm
                | Self::Xlsb
                | Self::Pptm
                | Self::Potm
                | Self::Ppsm
        )
    }

    /// Whether it is of the formats of 1997 to 2003, which may have macros without saying so.
    pub fn is_old(self) -> bool {
        matches!(self, Self::Doc | Self::Xls | Self::Ppt)
    }

    /// The same with macros.
    fn armed(self) -> Self {
        match self {
            Self::Docx => Self::Docm,
            Self::Dotx => Self::Dotm,
            Self::Xlsx => Self::Xlsm,
            Self::Xltx => Self::Xltm,
            Self::Pptx => Self::Pptm,
            Self::Potx => Self::Potm,
            Self::Ppsx => Self::Ppsm,
            Self::Docm
            | Self::Dotm
            | Self::Xlsm
            | Self::Xltm
            | Self::Xlsb
            | Self::Pptm
            | Self::Potm
            | Self::Ppsm
            | Self::Doc
            | Self::Xls
            | Self::Ppt
            | Self::Odt
            | Self::Ods
            | Self::Odp
            | Self::Html
            | Self::SpreadsheetXml
            | Self::Locked
            | Self::Zip
            | Self::Other => self,
        }
    }
}

/// How a workbook of Excel 5 to 2003 begins that is not put into a compound file, as some old programs write them.
pub(crate) const BARE: [u8; 2] = [0x09, 0x08];

/// Parts an archive may have.
pub(crate) const PARTS: usize = 10_000;
const TYPES_MOST: u64 = 1 << 20;
const UNPACKED: u64 = 1 << 30;
const RATIO: u64 = 200;

/// Tells what a file is by what is in it: its name does not count. Reads the directory of an archive and at most a megabyte of it.
///
/// Refuses an archive with more than 10000 parts, or one that says it unpacks to more than a gigabyte or 200 times its size
/// (`too_large`), and one that is cut off or changed (`damaged`).
pub fn kind<R: Read + Seek>(mut file: R) -> Result<Kind, Error> {
    look(&mut file, true)
}

/// The same for whoever goes on to unpack the file, and counts the bytes that come out of it.
pub(crate) fn of<R: Read + Seek>(file: &mut R) -> Result<Kind, Error> {
    look(file, false)
}

fn look<R: Read + Seek>(file: &mut R, wary: bool) -> Result<Kind, Error> {
    let length = file.seek(SeekFrom::End(0))?;
    file.seek(SeekFrom::Start(0))?;
    let mut first = Vec::new();
    file.by_ref().take(4096).read_to_end(&mut first)?;
    if first.starts_with(&BARE) {
        return Ok(Kind::Xls);
    }
    if first.starts_with(&compound::MARK) {
        return compound(file);
    }
    // An archive without a part begins with its end.
    if !first.starts_with(b"PK\x03\x04") && !first.starts_with(b"PK\x05\x06") {
        return Ok(of_text(&first).unwrap_or(Kind::Other));
    }
    let directory = Directory::read(file, PARTS)?;
    let unpacked = directory
        .entries
        .iter()
        .fold(0_u64, |sum, e| sum.saturating_add(e.size));
    // Small files may be packed well without being meant ill.
    if wary && (unpacked > UNPACKED || unpacked > (length * RATIO).max(TYPES_MOST)) {
        return Err(Error::TooLarge(Limit::Unpacked));
    }
    let mut scan = Scan::new(Stream::new(file, 2 * TYPES_MOST), 1 << 16);
    of_archive(&mut scan, &directory)
}

pub(crate) fn of_archive<R: Read + Seek>(
    scan: &mut Scan<R>,
    directory: &Directory,
) -> Result<Kind, Error> {
    let too_long = |name: &str| {
        directory
            .find(name)
            .is_some_and(|entry| entry.size > TYPES_MOST)
    };
    if too_long(package::TYPES) || too_long("_rels/.rels") {
        return Err(Error::TooLarge(Limit::Unpacked));
    }
    let Some(types) = Types::read(scan, directory)? else {
        return open_document(scan, directory);
    };
    let Some(main) = package::main_part(scan, directory)? else {
        return Ok(Kind::Zip);
    };
    if directory.find(&main).is_none() {
        return Err(Error::damaged(&main));
    }
    let said = types.of(&main);
    let macros = said.contains("macroenabled")
        || directory
            .entries
            .iter()
            .any(|e| crate::zip::key(&e.name).ends_with("vbaproject.bin"));
    let has = |word: &str| said.contains(word);
    let kind = if has("sheet.binary") {
        Kind::Xlsb
    } else if has("wordprocessingml.template") || has("ms-word.template") {
        Kind::Dotx
    } else if has("wordprocessingml.document") || has("ms-word.document") {
        Kind::Docx
    } else if has("spreadsheetml.template") || has("ms-excel.template") {
        Kind::Xltx
    } else if has("spreadsheetml.sheet") || has("ms-excel.sheet") {
        Kind::Xlsx
    } else if has("presentationml.template") || has("ms-powerpoint.template") {
        Kind::Potx
    } else if has("presentationml.slideshow") || has("ms-powerpoint.slideshow") {
        Kind::Ppsx
    } else if has("presentationml.presentation") || has("ms-powerpoint.presentation") {
        Kind::Pptx
    } else {
        return Ok(Kind::Zip);
    };
    Ok(if macros { kind.armed() } else { kind })
}

/// An OpenDocument file says what it is in a part called mimetype.
fn open_document<R: Read + Seek>(scan: &mut Scan<R>, directory: &Directory) -> Result<Kind, Error> {
    let Some(entry) = directory.find("mimetype").filter(|e| e.size < 200) else {
        return Ok(Kind::Zip);
    };
    let said = scan.stream.whole(entry, 200)?;
    let said = said.trim_ascii();
    let kind = match said.strip_suffix(b"-template").unwrap_or(said) {
        b"application/vnd.oasis.opendocument.text" => Kind::Odt,
        b"application/vnd.oasis.opendocument.spreadsheet" => Kind::Ods,
        b"application/vnd.oasis.opendocument.presentation" => Kind::Odp,
        _ => return Ok(Kind::Zip),
    };
    let manifest = directory.find("META-INF/manifest.xml");
    if let Some(entry) = manifest.filter(|e| e.size <= TYPES_MOST) {
        let said = scan.stream.whole(entry, TYPES_MOST)?;
        if memchr::memmem::find(&said, b"encryption-data").is_some() {
            return Ok(Kind::Locked);
        }
    }
    Ok(kind)
}

/// The names in a compound file tell what it is.
fn compound<R: Read + Seek>(file: &mut R) -> Result<Kind, Error> {
    let compound = Compound::open(file)?;
    let mut kind = Kind::Other;
    for name in compound.names() {
        // Names in there are the same whatever the case, and some programs write them in capitals.
        match name.to_ascii_lowercase().as_str() {
            "encryptedpackage" => return Ok(Kind::Locked),
            "worddocument" => kind = Kind::Doc,
            "workbook" | "book" => kind = Kind::Xls,
            "powerpoint document" => kind = Kind::Ppt,
            _ => {}
        }
    }
    Ok(kind)
}

/// Whether a text is a web page, or a workbook in the XML of 2003: programs give both out as `.xls`.
pub(crate) fn of_text(start: &[u8]) -> Option<Kind> {
    // Looked at letter by letter, two bytes each or one.
    let small: Vec<u8> = start
        .iter()
        .filter(|b| **b != 0)
        .map(u8::to_ascii_lowercase)
        .collect();
    let small = small
        .strip_prefix(b"\xEF\xBB\xBF")
        .or(small.strip_prefix(b"\xFF\xFE"))
        .or(small.strip_prefix(b"\xFE\xFF"))
        .unwrap_or(&small)
        .trim_ascii_start();
    let has = |word: &[u8]| memchr::memmem::find(small, word).is_some();
    if small.starts_with(b"%pdf-") || small.starts_with(b"{\\rtf") {
        return Some(Kind::Other);
    }
    if small.first() != Some(&b'<') {
        return None;
    }
    if has(b"urn:schemas-microsoft-com:office:spreadsheet") && has(b"<?xml") {
        return Some(Kind::SpreadsheetXml);
    }
    let page = [&b"<html"[..], b"<!doctype html", b"<table", b"<body"];
    page.iter().any(|p| has(p)).then_some(Kind::Html)
}
