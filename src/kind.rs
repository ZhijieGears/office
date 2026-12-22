use std::io::{Read, Seek, SeekFrom};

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
            | Self::Locked
            | Self::Zip
            | Self::Other => self,
        }
    }
}

/// How the files of 1997 to 2003 begin.
pub(crate) const COMPOUND: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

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
    of(&mut file)
}

pub(crate) fn of<R: Read + Seek>(file: &mut R) -> Result<Kind, Error> {
    let length = file.seek(SeekFrom::End(0))?;
    file.seek(SeekFrom::Start(0))?;
    let mut first = Vec::new();
    file.by_ref().take(512).read_to_end(&mut first)?;
    if first.starts_with(&COMPOUND) {
        return compound(file, &first);
    }
    // An archive without a part begins with its end.
    if !first.starts_with(b"PK\x03\x04") && !first.starts_with(b"PK\x05\x06") {
        return Ok(Kind::Other);
    }
    let directory = Directory::read(file, PARTS)?;
    let unpacked = directory
        .entries
        .iter()
        .fold(0_u64, |sum, e| sum.saturating_add(e.size));
    // Small files may be packed well without being meant ill.
    if unpacked > UNPACKED || unpacked > (length * RATIO).max(TYPES_MOST) {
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
    Ok(match said.trim_ascii() {
        b"application/vnd.oasis.opendocument.text" => Kind::Odt,
        b"application/vnd.oasis.opendocument.spreadsheet" => Kind::Ods,
        b"application/vnd.oasis.opendocument.presentation" => Kind::Odp,
        _ => Kind::Zip,
    })
}

/// A compound file is a small file system: the names in its directory tell what it is.
fn compound<R: Read + Seek>(file: &mut R, head: &[u8]) -> Result<Kind, Error> {
    let broken = || Error::damaged("");
    let word = |at: usize| {
        head.get(at..at + 4)
            .and_then(|b| b.try_into().ok())
            .map_or(u32::MAX, u32::from_le_bytes)
    };
    let shift = head.get(30).copied().unwrap_or(0);
    if head.len() < 512 || !matches!(shift, 9 | 12) {
        return Err(broken());
    }
    let sector = 1_u64 << shift;
    let read = |file: &mut R, n: u32| -> Result<Vec<u8>, Error> {
        let mut bytes = Vec::new();
        file.seek(SeekFrom::Start((u64::from(n) + 1) * sector))?;
        file.by_ref().take(sector).read_to_end(&mut bytes)?;
        if bytes.len() as u64 == sector {
            Ok(bytes)
        } else {
            Err(broken())
        }
    };
    // The first 109 sectors of the table that says which sector follows which: enough for files of seven megabytes, and the
    // directory is nearly always in front.
    let follows = |file: &mut R, n: u32| -> Result<Option<u32>, Error> {
        let per = (sector / 4) as u32;
        let table = (n / per) as usize;
        if table >= 109 {
            return Ok(None);
        }
        let bytes = read(file, word(76 + table * 4))?;
        let at = (n % per) as usize * 4;
        let next = bytes.get(at..at + 4).and_then(|b| b.try_into().ok());
        Ok(next.map(u32::from_le_bytes).filter(|n| *n < 0xFFFF_FFFA))
    };
    let mut at = word(48);
    let mut entries: Vec<(String, [u32; 3])> = Vec::new();
    for _ in 0..64 {
        for entry in read(file, at)?.as_chunks::<128>().0 {
            let name = entry
                .as_chunks::<2>()
                .0
                .iter()
                .take(32)
                .map(|c| u16::from_le_bytes(*c))
                .take_while(|c| *c != 0)
                .map(|c| char::from_u32(u32::from(c)).unwrap_or('?'))
                .collect();
            let link = |at: usize| {
                let bytes = entry.get(at..at + 4).and_then(|b| b.try_into().ok());
                bytes.map_or(u32::MAX, u32::from_le_bytes)
            };
            entries.push((name, [link(68), link(72), link(76)]));
        }
        match follows(file, at)? {
            Some(next) => at = next,
            None => break,
        }
    }
    // Only what is right under the root counts: a document may have a workbook inside.
    let mut open: Vec<u32> = entries
        .first()
        .map(|(_, [_, _, child])| *child)
        .into_iter()
        .collect();
    let mut kind = Kind::Other;
    for _ in 0..entries.len() {
        let Some((name, [left, right, _])) =
            open.pop().map(|n| n as usize).and_then(|n| entries.get(n))
        else {
            if open.is_empty() {
                break;
            }
            continue;
        };
        open.extend([*left, *right].into_iter().filter(|n| *n != u32::MAX));
        match name.as_str() {
            "EncryptedPackage" => return Ok(Kind::Locked),
            "WordDocument" => kind = Kind::Doc,
            "Workbook" | "Book" => kind = Kind::Xls,
            "PowerPoint Document" => kind = Kind::Ppt,
            _ => {}
        }
    }
    Ok(kind)
}
