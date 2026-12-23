//! The archive an Office file is: its directory read strictly, one part at a time unpacked as a stream, and an archive written
//! without ever going back in it.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};

use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};

use crate::error::{Error, Limit};

const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
const DESCRIPTOR: u32 = 0x0807_4b50;
const END64: u32 = 0x0606_4b50;
const LOCATOR64: u32 = 0x0706_4b50;
const IN: usize = 32 << 10;

fn u16_at(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2)
        .and_then(|s| s.try_into().ok())
        .map_or(0, u16::from_le_bytes)
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4)
        .and_then(|s| s.try_into().ok())
        .map_or(0, u32::from_le_bytes)
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 8)
        .and_then(|s| s.try_into().ok())
        .map_or(0, u64::from_le_bytes)
}

/// One part of an archive, as its directory describes it.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub name: String,
    pub stored: bool,
    pub locked: bool,
    pub crc: u32,
    /// Bytes in the archive, and bytes unpacked, by what the directory says.
    pub packed: u64,
    pub size: u64,
    header: u64,
}

/// What an archive holds.
#[derive(Debug, Default)]
pub(crate) struct Directory {
    pub entries: Vec<Entry>,
    /// By name in small letters: names of parts are the same whatever their case.
    names: HashMap<String, usize>,
}

/// The name of a part as it is compared: no slash before it, in small letters.
pub(crate) fn key(name: &str) -> String {
    name.trim_start_matches('/').to_ascii_lowercase()
}

impl Directory {
    /// Reads the directory at the end of a file; no part is touched.
    pub fn read<R: Read + Seek>(file: &mut R, most: usize) -> Result<Self, Error> {
        let broken = || Error::damaged("");
        let length = file.seek(SeekFrom::End(0))?;
        let tail = length.min(22 + 0xFFFF);
        let from = length - tail;
        file.seek(SeekFrom::Start(from))?;
        let mut end = Vec::new();
        file.by_ref().take(tail).read_to_end(&mut end)?;
        let at = memchr::memmem::rfind(&end, &END.to_le_bytes()).ok_or_else(broken)?;
        let record = end.get(at..at + 22).ok_or_else(broken)?;
        let mut count = u64::from(u16_at(record, 10));
        let mut size = u64::from(u32_at(record, 12));
        let mut offset = u64::from(u32_at(record, 16));
        let mut stop = from + at as u64;
        if count == 0xFFFF || size == 0xFFFF_FFFF || offset == 0xFFFF_FFFF {
            let locator = at.checked_sub(20).and_then(|l| end.get(l..at));
            if let Some(locator) = locator.filter(|l| u32_at(l, 0) == LOCATOR64) {
                stop = u64_at(locator, 8);
                file.seek(SeekFrom::Start(stop))?;
                let mut wide = [0; 56];
                file.read_exact(&mut wide).map_err(|_| broken())?;
                if u32_at(&wide, 0) != END64 {
                    return Err(broken());
                }
                count = u64_at(&wide, 32);
                size = u64_at(&wide, 40);
                offset = u64_at(&wide, 48);
            }
        }
        if count > most as u64 {
            return Err(Error::TooLarge(Limit::Parts));
        }
        // The directory ends where its end record begins: nothing is hidden between them or before the first part.
        if offset.checked_add(size) != Some(stop) || size > 1 << 28 {
            return Err(broken());
        }
        file.seek(SeekFrom::Start(offset))?;
        let mut bytes = Vec::new();
        file.by_ref().take(size).read_to_end(&mut bytes)?;
        let mut found = Self::default();
        let mut rest = bytes.as_slice();
        for _ in 0..count {
            if rest.len() < 46 || u32_at(rest, 0) != CENTRAL {
                return Err(broken());
            }
            let name = usize::from(u16_at(rest, 28));
            let extra = usize::from(u16_at(rest, 30));
            let next = 46 + name + extra + usize::from(u16_at(rest, 32));
            let words = rest.get(46..46 + name).ok_or_else(broken)?;
            let method = u16_at(rest, 10);
            let mut entry = Entry {
                // Some programs write the paths of Windows.
                name: String::from_utf8_lossy(words).replace('\\', "/"),
                stored: method == 0,
                locked: u16_at(rest, 8) & 1 != 0 || !matches!(method, 0 | 8),
                crc: u32_at(rest, 16),
                packed: u64::from(u32_at(rest, 20)),
                size: u64::from(u32_at(rest, 24)),
                header: u64::from(u32_at(rest, 42)),
            };
            entry.widen(rest.get(46 + name..46 + name + extra).ok_or_else(broken)?);
            if entry.header >= offset || entry.packed > offset {
                return Err(broken());
            }
            // Two parts of one name: programs differ on which one counts.
            if found
                .names
                .insert(key(&entry.name), found.entries.len())
                .is_some()
            {
                return Err(broken());
            }
            found.entries.push(entry);
            rest = rest.get(next..).ok_or_else(broken)?;
        }
        Ok(found)
    }

    pub fn find(&self, name: &str) -> Option<&Entry> {
        self.names
            .get(&key(name))
            .and_then(|i| self.entries.get(*i))
    }
}

impl Entry {
    /// Sizes over four gigabytes stand in a field of their own, only those that do not fit.
    fn widen(&mut self, mut extra: &[u8]) {
        while extra.len() >= 4 {
            let size = usize::from(u16_at(extra, 2));
            let Some(field) = extra.get(4..4 + size) else {
                return;
            };
            if u16_at(extra, 0) == 1 {
                let mut at = 0;
                for value in [&mut self.size, &mut self.packed, &mut self.header] {
                    if *value == 0xFFFF_FFFF && at + 8 <= field.len() {
                        *value = u64_at(field, at);
                        at += 8;
                    }
                }
            }
            extra = extra.get(4 + size..).unwrap_or_default();
        }
    }
}

/// Unpacks the parts of an archive, one after the other, with the same buffers.
#[derive(Debug)]
pub(crate) struct Stream<R> {
    file: R,
    inflate: Decompress,
    input: Vec<u8>,
    at: usize,
    end: usize,
    /// Packed bytes still in the file.
    left: u64,
    stored: bool,
    done: bool,
    crc: crc32fast::Hasher,
    want: (u32, u64),
    out: u64,
    /// Unpacked bytes all parts together may still have.
    budget: u64,
    name: String,
}

impl<R: Read + Seek> Stream<R> {
    pub fn new(file: R, budget: u64) -> Self {
        Self {
            file,
            inflate: Decompress::new(false),
            input: vec![0; IN],
            at: 0,
            end: 0,
            left: 0,
            stored: true,
            done: true,
            crc: crc32fast::Hasher::new(),
            want: (0, 0),
            out: 0,
            budget,
            name: String::new(),
        }
    }

    pub fn into_file(self) -> R {
        self.file
    }

    /// The part being unpacked.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn damaged(&self) -> Error {
        Error::damaged(&self.name)
    }

    fn seek(&mut self, entry: &Entry) -> Result<(), Error> {
        self.name.clone_from(&entry.name);
        self.file.seek(SeekFrom::Start(entry.header))?;
        let mut head = [0; 30];
        let whole = self.file.read_exact(&mut head).is_ok();
        if !whole || u32_at(&head, 0) != LOCAL {
            return Err(self.damaged());
        }
        let skip = i64::from(u16_at(&head, 26)) + i64::from(u16_at(&head, 28));
        self.file.seek(SeekFrom::Current(skip))?;
        Ok(())
    }

    /// Goes to the beginning of a part.
    pub fn open(&mut self, entry: &Entry) -> Result<(), Error> {
        self.seek(entry)?;
        if entry.locked {
            return Err(self.damaged());
        }
        if entry.size > self.budget {
            return Err(Error::TooLarge(Limit::Unpacked));
        }
        self.inflate.reset(false);
        self.crc.reset();
        (self.at, self.end, self.out) = (0, 0, 0);
        self.left = entry.packed;
        self.stored = entry.stored;
        self.want = (entry.crc, entry.size);
        self.done = false;
        Ok(())
    }

    fn refill(&mut self) -> Result<(), Error> {
        if self.at < self.end || self.left == 0 {
            return Ok(());
        }
        let most = usize::try_from(self.left).unwrap_or(IN).min(IN);
        let room = self.input.get_mut(..most).unwrap_or_default();
        let got = self.file.read(room)?;
        if got == 0 {
            return Err(self.damaged());
        }
        (self.at, self.end) = (0, got);
        self.left -= got as u64;
        Ok(())
    }

    /// The next bytes of the part; none at its end, once they are what the directory promised.
    pub fn fill(&mut self, out: &mut [u8]) -> Result<usize, Error> {
        if self.done || out.is_empty() {
            return Ok(0);
        }
        loop {
            self.refill()?;
            let input = self.input.get(self.at..self.end).unwrap_or_default();
            let (used, got, ended) = if self.stored {
                let n = input.len().min(out.len());
                for (to, from) in out.iter_mut().zip(input) {
                    *to = *from;
                }
                (n, n, n == 0)
            } else {
                let (before_in, before_out) = (self.inflate.total_in(), self.inflate.total_out());
                let status = self
                    .inflate
                    .decompress(input, out, FlushDecompress::None)
                    .map_err(|_| Error::damaged(&self.name))?;
                let used = self.inflate.total_in() - before_in;
                let got = self.inflate.total_out() - before_out;
                let ended = matches!(status, Status::StreamEnd);
                if used == 0 && got == 0 && !ended && self.left == 0 {
                    return Err(self.damaged());
                }
                (used as usize, got as usize, ended)
            };
            self.at += used;
            self.out += got as u64;
            // By what really comes out, not by what the file says of itself.
            if got as u64 > self.budget {
                return Err(Error::TooLarge(Limit::Unpacked));
            }
            self.budget -= got as u64;
            self.crc.update(out.get(..got).unwrap_or_default());
            if ended {
                self.done = true;
                if (self.crc.clone().finalize(), self.out) != self.want {
                    return Err(self.damaged());
                }
            }
            if got > 0 || ended {
                return Ok(got);
            }
        }
    }

    /// A whole part, at most so long.
    pub fn whole(&mut self, entry: &Entry, most: u64) -> Result<Vec<u8>, Error> {
        if entry.size > most {
            return Err(Error::TooLarge(Limit::Unpacked));
        }
        self.open(entry)?;
        // The size is only a promise until it is kept: no more than a megabyte is taken on its word.
        let mut all = vec![0; (entry.size as usize).min(1 << 20) + 1];
        let mut len = 0;
        loop {
            let got = self.fill(all.get_mut(len..).unwrap_or_default())?;
            if got == 0 {
                break;
            }
            len += got;
            if len as u64 > most {
                return Err(Error::TooLarge(Limit::Unpacked));
            }
            if len == all.len() {
                all.resize(len * 2, 0);
            }
        }
        all.truncate(len);
        Ok(all)
    }

    /// The bytes of a part as they are packed.
    pub fn packed(&mut self, entry: &Entry) -> Result<Vec<u8>, Error> {
        self.seek(entry)?;
        let mut all = Vec::new();
        self.file
            .by_ref()
            .take(entry.packed)
            .read_to_end(&mut all)?;
        if all.len() as u64 != entry.packed {
            return Err(self.damaged());
        }
        Ok(all)
    }
}

/// A part packed already, to be written as it is.
#[derive(Clone, Debug)]
pub(crate) struct Packed {
    pub stored: bool,
    pub crc: u32,
    pub size: u32,
    pub bytes: Vec<u8>,
}

struct Written {
    name: String,
    flags: u16,
    stored: bool,
    crc: u32,
    packed: u32,
    size: u32,
    header: u32,
}

/// Writes an archive from its beginning to its end. The same parts always give the same bytes.
pub(crate) struct Writer<W> {
    out: W,
    at: u64,
    deflate: Compress,
    buffer: Vec<u8>,
    parts: Vec<Written>,
    crc: crc32fast::Hasher,
    size: u64,
    from: u64,
}

fn narrow(n: u64) -> Result<u32, Error> {
    u32::try_from(n).map_err(|_| Error::TooLarge(Limit::Output))
}

impl<W: Write> Writer<W> {
    pub fn new(out: W, level: u32) -> Self {
        Self {
            out,
            at: 0,
            deflate: Compress::new(Compression::new(level), false),
            buffer: Vec::with_capacity(64 << 10),
            parts: Vec::new(),
            crc: crc32fast::Hasher::new(),
            size: 0,
            from: 0,
        }
    }

    fn put(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.out.write_all(bytes)?;
        self.at += bytes.len() as u64;
        Ok(())
    }

    fn head(&mut self, part: &Written) -> Result<(), Error> {
        let mut head = Vec::with_capacity(30 + part.name.len());
        head.extend(LOCAL.to_le_bytes());
        part.common(&mut head);
        head.extend(0_u16.to_le_bytes());
        head.extend(part.name.as_bytes());
        self.put(&head)
    }

    /// Begins a part whose bytes come bit by bit.
    pub fn begin(&mut self, name: &str) -> Result<(), Error> {
        let part = Written {
            name: name.to_owned(),
            // Its sizes follow it.
            flags: 0x0808,
            stored: false,
            crc: 0,
            packed: 0,
            size: 0,
            header: narrow(self.at)?,
        };
        self.head(&part)?;
        self.parts.push(part);
        self.deflate.reset();
        self.crc.reset();
        self.size = 0;
        self.from = self.at;
        Ok(())
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.crc.update(bytes);
        self.size += bytes.len() as u64;
        self.pack(bytes, FlushCompress::None)
    }

    fn pack(&mut self, mut bytes: &[u8], flush: FlushCompress) -> Result<(), Error> {
        loop {
            self.buffer.clear();
            let before = self.deflate.total_in();
            let status = self
                .deflate
                .compress_vec(bytes, &mut self.buffer, flush)
                .map_err(|e| Error::Io(e.into()))?;
            let used = (self.deflate.total_in() - before) as usize;
            bytes = bytes.get(used..).unwrap_or_default();
            self.out.write_all(&self.buffer)?;
            self.at += self.buffer.len() as u64;
            let ended = if matches!(flush, FlushCompress::Finish) {
                matches!(status, Status::StreamEnd)
            } else {
                bytes.is_empty() && self.buffer.len() < self.buffer.capacity()
            };
            if ended {
                return Ok(());
            }
        }
    }

    pub fn end(&mut self) -> Result<(), Error> {
        self.pack(&[], FlushCompress::Finish)?;
        let (crc, size) = (self.crc.clone().finalize(), narrow(self.size)?);
        let packed = narrow(self.at - self.from)?;
        let mut after = [0; 16];
        for (to, from) in after.iter_mut().zip(
            [DESCRIPTOR, crc, packed, size]
                .into_iter()
                .flat_map(u32::to_le_bytes),
        ) {
            *to = from;
        }
        self.put(&after)?;
        if let Some(part) = self.parts.last_mut() {
            (part.crc, part.packed, part.size) = (crc, packed, size);
        }
        Ok(())
    }

    /// A part that is there whole.
    pub fn part(&mut self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.deflate.reset();
        let packed = pack(&mut self.deflate, bytes)?;
        self.packed(name, &packed)
    }

    /// Writes a part that is packed already in its own way, as pictures are.
    pub fn stored(&mut self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        let part = Packed {
            stored: true,
            crc: crc32fast::hash(bytes),
            size: narrow(bytes.len() as u64)?,
            bytes: bytes.to_vec(),
        };
        self.packed(name, &part)
    }

    /// A part as it was packed before.
    pub fn packed(&mut self, name: &str, part: &Packed) -> Result<(), Error> {
        let written = Written {
            name: name.to_owned(),
            flags: 0x0800,
            stored: part.stored,
            crc: part.crc,
            packed: narrow(part.bytes.len() as u64)?,
            size: part.size,
            header: narrow(self.at)?,
        };
        self.head(&written)?;
        self.put(&part.bytes)?;
        self.parts.push(written);
        Ok(())
    }

    pub fn finish(mut self) -> Result<W, Error> {
        let from = narrow(self.at)?;
        let parts = std::mem::take(&mut self.parts);
        let count = u16::try_from(parts.len()).map_err(|_| Error::TooLarge(Limit::Parts))?;
        let mut all = Vec::with_capacity(parts.len() * 80 + 22);
        for part in &parts {
            all.extend(CENTRAL.to_le_bytes());
            all.extend(20_u16.to_le_bytes());
            part.common(&mut all);
            all.extend([0; 12]);
            all.extend(part.header.to_le_bytes());
            all.extend(part.name.as_bytes());
        }
        let size = narrow(all.len() as u64)?;
        all.extend(END.to_le_bytes());
        all.extend([0; 4]);
        all.extend(count.to_le_bytes());
        all.extend(count.to_le_bytes());
        all.extend(size.to_le_bytes());
        all.extend(from.to_le_bytes());
        all.extend([0; 2]);
        self.put(&all)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

impl Written {
    /// What the head of a part and its line in the directory have in common, up to the length of its name.
    fn common(&self, to: &mut Vec<u8>) {
        to.extend(20_u16.to_le_bytes());
        to.extend(self.flags.to_le_bytes());
        to.extend(if self.stored { 0_u16 } else { 8 }.to_le_bytes());
        // Midnight of the first day an archive knows, 1980-01-01.
        to.extend([0, 0, 0x21, 0]);
        to.extend(self.crc.to_le_bytes());
        to.extend(self.packed.to_le_bytes());
        to.extend(self.size.to_le_bytes());
        to.extend((self.name.len() as u16).to_le_bytes());
    }
}

/// Packs bytes that are all there.
pub(crate) fn pack(deflate: &mut Compress, bytes: &[u8]) -> Result<Packed, Error> {
    let mut all = Vec::with_capacity(bytes.len() / 3 + 64);
    let mut rest = bytes;
    loop {
        let before = deflate.total_in();
        let status = deflate
            .compress_vec(rest, &mut all, FlushCompress::Finish)
            .map_err(|e| Error::Io(e.into()))?;
        rest = rest
            .get((deflate.total_in() - before) as usize..)
            .unwrap_or_default();
        if matches!(status, Status::StreamEnd) {
            break;
        }
        all.reserve(all.len().max(1024));
    }
    Ok(Packed {
        stored: false,
        crc: crc32fast::hash(bytes),
        size: narrow(bytes.len() as u64)?,
        bytes: all,
    })
}
