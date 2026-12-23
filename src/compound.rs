//! Compound files ([MS-CFB]): small file systems that Office kept its files in until 2003, and keeps locked ones in to this day.

use std::io::{Read, Seek, SeekFrom};

use crate::error::{Error, Limit};

pub(crate) const MARK: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
/// Numbers of sectors from here on say something else.
const LAST: u32 = 0xFFFF_FFFA;
/// Entries of the directory that are looked at: Office files have some dozens.
const ENTRIES: usize = 4096;

/// A stream: where it begins and how long it is.
#[derive(Clone, Debug)]
struct Entry {
    name: String,
    sides: [u32; 2],
    child: u32,
    from: u32,
    size: u64,
}

pub(crate) struct Compound<'f, R> {
    file: &'f mut R,
    /// Bytes of a sector.
    sector: u64,
    /// The sectors with the table that says which sector follows which.
    table: Vec<u32>,
    /// The sector of that table looked at last.
    last: (u32, Vec<u8>),
    small_from: u32,
    small_below: u64,
    entries: Vec<Entry>,
    /// Bytes of the file.
    length: u64,
}

fn word(bytes: &[u8], at: usize) -> u32 {
    bytes
        .get(at..at + 4)
        .and_then(|b| b.try_into().ok())
        .map_or(u32::MAX, u32::from_le_bytes)
}

fn broken() -> Error {
    Error::damaged("")
}

impl<'f, R: Read + Seek> Compound<'f, R> {
    /// Reads the directory.
    pub fn open(file: &'f mut R) -> Result<Self, Error> {
        let length = file.seek(SeekFrom::End(0))?;
        file.seek(SeekFrom::Start(0))?;
        let mut head = Vec::new();
        file.by_ref().take(512).read_to_end(&mut head)?;
        let shift = head.get(30).copied().unwrap_or(0);
        if head.len() < 512 || !head.starts_with(&MARK) || !matches!(shift, 9 | 12) {
            return Err(broken());
        }
        let mut all = Self {
            file,
            sector: 1 << shift,
            table: (0..109).map(|n| word(&head, 76 + n * 4)).collect(),
            last: (u32::MAX, Vec::new()),
            small_from: word(&head, 60),
            small_below: u64::from(word(&head, 56)),
            entries: Vec::new(),
            length,
        };
        // Files over seven megabytes go on naming the sectors of the table in sectors of their own.
        let per = (all.sector / 4) as usize - 1;
        let mut more = word(&head, 68);
        for _ in 0..word(&head, 72).min(4096) {
            if more >= LAST {
                break;
            }
            let bytes = all.read_sector(more)?;
            all.table.extend((0..per).map(|n| word(&bytes, n * 4)));
            more = word(&bytes, per * 4);
        }
        let mut at = word(&head, 48);
        while all.entries.len() < ENTRIES {
            let bytes = all.read_sector(at)?;
            for entry in bytes.as_chunks::<128>().0 {
                let name = entry
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .take(32)
                    .map(|c| u16::from_le_bytes(*c))
                    .take_while(|c| *c != 0)
                    .map(|c| char::from_u32(u32::from(c)).unwrap_or('?'))
                    .collect();
                // Files with sectors of 512 bytes have rubbish in the upper half of a size.
                let high = if shift == 12 { word(entry, 124) } else { 0 };
                all.entries.push(Entry {
                    name,
                    sides: [word(entry, 68), word(entry, 72)],
                    child: word(entry, 76),
                    from: word(entry, 116),
                    size: u64::from(word(entry, 120)) | u64::from(high) << 32,
                });
            }
            match all.follows(at)? {
                Some(next) => at = next,
                None => break,
            }
        }
        Ok(all)
    }

    fn read_sector(&mut self, n: u32) -> Result<Vec<u8>, Error> {
        let mut bytes = Vec::new();
        self.file
            .seek(SeekFrom::Start((u64::from(n) + 1) * self.sector))?;
        self.file
            .by_ref()
            .take(self.sector)
            .read_to_end(&mut bytes)?;
        if bytes.is_empty() {
            return Err(broken());
        }
        // Some programs leave the last sector short.
        bytes.resize(self.sector as usize, 0);
        Ok(bytes)
    }

    fn follows(&mut self, n: u32) -> Result<Option<u32>, Error> {
        let per = (self.sector / 4) as u32;
        let table = self.table.get((n / per) as usize).copied();
        let table = table.filter(|t| *t < LAST).ok_or_else(broken)?;
        if self.last.0 != table {
            self.last = (table, self.read_sector(table)?);
        }
        let next = word(&self.last.1, (n % per) as usize * 4);
        Ok((next < LAST).then_some(next))
    }

    /// The names right under the root: a document may have a workbook further down.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.children().into_iter().map(|e| e.name.as_str())
    }

    fn children(&self) -> Vec<&Entry> {
        let mut open: Vec<u32> = self.entries.first().map(|e| e.child).into_iter().collect();
        let mut all = Vec::new();
        while let Some(n) = open.pop() {
            // No entry is there twice, else the directory runs in a circle.
            if all.len() > self.entries.len() {
                break;
            }
            if let Some(entry) = self.entries.get(n as usize) {
                all.push(entry);
                open.extend(entry.sides.iter().filter(|n| **n != u32::MAX));
            }
        }
        all
    }

    /// The bytes of a stream right under the root; none where there is no such stream.
    pub fn stream(&mut self, name: &str, most: u64) -> Result<Option<Vec<u8>>, Error> {
        let found = self
            .children()
            .into_iter()
            .find(|e| e.name.eq_ignore_ascii_case(name));
        let Some(Entry { from, size, .. }) = found.cloned() else {
            return Ok(None);
        };
        if size > most {
            return Err(Error::TooLarge(Limit::Unpacked));
        }
        if size >= self.small_below {
            return self.chain(from, size).map(Some);
        }
        // Small ones lie together in one stream, in sectors of 64 bytes that have a table of their own.
        let root = self.entries.first().cloned().ok_or_else(broken)?;
        if root.size > most {
            return Err(Error::TooLarge(Limit::Unpacked));
        }
        let all = self.chain(root.from, root.size)?;
        let sectors = (root.size / 64 + 1) * 4;
        let table = self.chain(self.small_from, sectors.next_multiple_of(self.sector))?;
        let mut out = Vec::with_capacity(size as usize);
        let mut at = from;
        while (out.len() as u64) < size && at < LAST {
            let from = at as usize * 64;
            let piece = all.get(from..all.len().min(from + 64));
            out.extend_from_slice(piece.filter(|p| !p.is_empty()).ok_or_else(broken)?);
            at = word(&table, at as usize * 4);
        }
        if (out.len() as u64) < size {
            return Err(broken());
        }
        out.truncate(size as usize);
        Ok(Some(out))
    }

    /// So many bytes from the sectors that follow one another; fewer if there are no more.
    fn chain(&mut self, from: u32, size: u64) -> Result<Vec<u8>, Error> {
        // Sectors that follow one another in a circle would go on for as long as the size says.
        if size > self.length.saturating_add(self.sector) {
            return Err(broken());
        }
        let mut out = Vec::new();
        let mut at = Some(from).filter(|n| *n < LAST);
        while let Some(n) = at.filter(|_| (out.len() as u64) < size) {
            out.extend_from_slice(&self.read_sector(n)?);
            at = self.follows(n)?;
        }
        out.truncate(usize::try_from(size).unwrap_or(usize::MAX));
        Ok(out)
    }
}

/// Something to be written: its name, what is in it, and the entries left, right and below it.
#[cfg(feature = "password")]
struct Made<'b> {
    name: &'b str,
    /// None for a folder.
    bytes: Option<&'b [u8]>,
    links: [u32; 3],
}

/// Writes the compound file of an archive under a password: its two streams, and those that say how it is locked, which are the same in every file ([MS-OFFCRYPTO] 2.1 and 2.2).
#[cfg(feature = "password")]
pub(crate) fn locked(info: &[u8], package: &[u8]) -> Vec<u8> {
    const NONE: u32 = u32::MAX;
    const ENDS: u32 = 0xFFFF_FFFE;
    const TABLE: u32 = 0xFFFF_FFFD;
    let text = |s: &str| {
        // Behind its length in bytes, filled up to four.
        let units: Vec<u8> = s.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut out = (units.len() as u32).to_le_bytes().to_vec();
        out.extend_from_slice(&units);
        out.resize(out.len().next_multiple_of(4), 0);
        out
    };
    let versions: Vec<u8> = [1_u16, 0, 1, 0, 1, 0]
        .iter()
        .flat_map(|n| n.to_le_bytes())
        .collect();
    let words = |all: &[u32]| {
        all.iter()
            .flat_map(|n| n.to_le_bytes())
            .collect::<Vec<u8>>()
    };
    let version = [text("Microsoft.Container.DataSpaces"), versions.clone()].concat();
    let entry = [
        words(&[1, 0]),
        text("EncryptedPackage"),
        text("StrongEncryptionDataSpace"),
    ]
    .concat();
    let map = [words(&[8, 1, entry.len() as u32 + 4]), entry].concat();
    let space = [words(&[8, 1]), text("StrongEncryptionTransform")].concat();
    let id = text("{FF9A3F03-56EF-4613-BDD5-5A41C1D07246}");
    let primary = [
        words(&[id.len() as u32 + 8, 1]),
        id,
        text("Microsoft.Container.EncryptionTransform"),
        versions,
        words(&[0, 0, 0, 4]),
    ]
    .concat();
    // Names of one folder are sorted by their length first; each entry has the shorter ones left and the longer ones right.
    let all = [
        Made {
            name: "Root Entry",
            bytes: None,
            links: [NONE, NONE, 2],
        },
        Made {
            name: "\u{6}DataSpaces",
            bytes: None,
            links: [NONE, NONE, 5],
        },
        Made {
            name: "EncryptionInfo",
            bytes: Some(info),
            links: [1, 3, NONE],
        },
        Made {
            name: "EncryptedPackage",
            bytes: Some(package),
            links: [NONE, NONE, NONE],
        },
        Made {
            name: "Version",
            bytes: Some(&version),
            links: [NONE, NONE, NONE],
        },
        Made {
            name: "DataSpaceMap",
            bytes: Some(&map),
            links: [4, 7, NONE],
        },
        Made {
            name: "DataSpaceInfo",
            bytes: None,
            links: [NONE, NONE, 8],
        },
        Made {
            name: "TransformInfo",
            bytes: None,
            links: [6, NONE, 9],
        },
        Made {
            name: "StrongEncryptionDataSpace",
            bytes: Some(&space),
            links: [NONE, NONE, NONE],
        },
        Made {
            name: "StrongEncryptionTransform",
            bytes: None,
            links: [NONE, NONE, 10],
        },
        Made {
            name: "\u{6}Primary",
            bytes: Some(&primary),
            links: [NONE, NONE, NONE],
        },
    ];
    let mut body: Vec<u8> = Vec::new();
    let mut table: Vec<u32> = Vec::new();
    // Puts bytes into sectors of their own that follow one another, and gives the first.
    let mut put = |bytes: &[u8], table: &mut Vec<u32>| {
        if bytes.is_empty() {
            return ENDS;
        }
        let first = table.len() as u32;
        body.extend_from_slice(bytes);
        body.resize(body.len().next_multiple_of(512), 0);
        let last = (body.len() / 512) as u32;
        table.extend(first + 1..last);
        table.push(ENDS);
        first
    };
    let mut small: Vec<u8> = Vec::new();
    let mut small_table: Vec<u32> = Vec::new();
    let mut places = Vec::new();
    for made in &all {
        let bytes = made.bytes.unwrap_or_default();
        places.push(if made.bytes.is_none() {
            0
        } else if bytes.len() >= 4096 {
            put(bytes, &mut table)
        } else {
            let first = small_table.len() as u32;
            small.extend_from_slice(bytes);
            small.resize(small.len().next_multiple_of(64), 0);
            small_table.extend(first + 1..(small.len() / 64) as u32);
            small_table.push(ENDS);
            first
        });
    }
    let small_at = put(&small, &mut table);
    let mut listed = words(&small_table);
    listed.resize(listed.len().next_multiple_of(512), 0xFF);
    let small_table_at = put(&listed, &mut table);
    let mut directory = Vec::new();
    for (n, (made, place)) in all.iter().zip(places).enumerate() {
        let units: Vec<u16> = made.name.encode_utf16().collect();
        let mut entry: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
        entry.resize(64, 0);
        entry.extend((units.len() as u16 * 2 + 2).to_le_bytes());
        // A root is 5, a folder 1, a stream 2; all are black but the one that would make a side longer.
        let kind = if n == 0 {
            5
        } else if made.bytes.is_some() {
            2
        } else {
            1
        };
        entry.extend([kind, u8::from(n != 6)]);
        entry.extend(words(&made.links));
        entry.resize(116, 0);
        let (from, size) = if n == 0 {
            (small_at, small.len())
        } else {
            (place, made.bytes.map_or(0, <[u8]>::len))
        };
        entry.extend(words(&[from, size as u32, 0]));
        directory.extend(entry);
    }
    // An entry nobody uses names no others.
    let mut unused = vec![0; 128];
    for b in unused.iter_mut().skip(68).take(12) {
        *b = 0xFF;
    }
    while !directory.len().is_multiple_of(512) {
        directory.extend_from_slice(&unused);
    }
    let directory_at = put(&directory, &mut table);
    // The table has to hold the sectors it is in itself, and those that name more than the first 109 of these.
    let (mut tables, mut more) = (0, 0);
    loop {
        let need = (table.len() + tables + more).div_ceil(128);
        let need_more = need.saturating_sub(109).div_ceil(127);
        if (need, need_more) == (tables, more) {
            break;
        }
        (tables, more) = (need, need_more);
    }
    let first_table = table.len() as u32;
    let first_more = first_table + tables as u32;
    table.extend(std::iter::repeat_n(TABLE, tables));
    table.extend(std::iter::repeat_n(0xFFFF_FFFC, more));
    table.resize(tables * 128, NONE);
    let mut out = MARK.to_vec();
    out.resize(24, 0);
    for n in [0x3E_u16, 3, 0xFFFE, 9, 6] {
        out.extend(n.to_le_bytes());
    }
    out.resize(44, 0);
    let more_at = if more > 0 { first_more } else { ENDS };
    out.extend(words(&[
        tables as u32,
        directory_at,
        0,
        4096,
        small_table_at,
        (listed.len() / 512) as u32,
        more_at,
        more as u32,
    ]));
    let named: Vec<u32> = (first_table..first_more).collect();
    let (first, rest) = named.split_at_checked(109).unwrap_or((&named, &[]));
    out.extend(words(first));
    out.resize(512, 0xFF);
    out.append(&mut body);
    out.extend(words(&table));
    for (n, part) in (1..).zip(rest.chunks(127)) {
        let mut sector = words(part);
        sector.resize(508, 0xFF);
        let next = if n == more as u32 {
            ENDS
        } else {
            first_more + n
        };
        sector.extend(next.to_le_bytes());
        out.extend(sector);
    }
    out
}
