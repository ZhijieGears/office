//! The password of Word, Excel and PowerPoint files since 2007 ([MS-OFFCRYPTO]): the whole archive is encrypted within a compound file.

use std::io::Cursor;

use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use aes::{Aes128, Aes192, Aes256, Block};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha384, Sha512};

use crate::compound::{self, Compound};
use crate::error::{Error, Limit};
use crate::kind::{self, Kind};
use crate::tree::Tree;
use crate::xml::Tag;

/// How often Office hashes a password before it is a key, so that guessing takes long; and the most a file may ask for.
const TURNS: u32 = 100_000;
const MOST_TURNS: u32 = 1_000_000;
const INFO: &str = "EncryptionInfo";
const PACKAGE: &str = "EncryptedPackage";
/// What a part of the hash of the password is for (2.3.4.13 and 2.3.4.14).
const INPUT: [u8; 8] = [0xFE, 0xA7, 0xD2, 0x76, 0x3B, 0x4B, 0x9E, 0x79];
const VALUE: [u8; 8] = [0xD7, 0xAA, 0x0F, 0x6D, 0x30, 0x61, 0x34, 0x4E];
const SECRET: [u8; 8] = [0x14, 0x6E, 0x0B, 0xE7, 0xAB, 0xAC, 0xD0, 0xD6];
const WHOLE_KEY: [u8; 8] = [0x5F, 0xB2, 0xAD, 0x01, 0x0C, 0xB9, 0xE1, 0xF6];
const WHOLE_VALUE: [u8; 8] = [0xA0, 0x67, 0x7F, 0x02, 0xB2, 0x2C, 0x84, 0x33];
const PIECE: usize = 4096;

/// Opens a `.docx`, `.xlsx` or `.pptx` that is under a password: gives the file as it was before. A file without one is [`Error::WrongKind`], a wrong password [`Error::Password`].
///
/// Files of 1997 to 2003 and OpenDocument have other locks, which are not opened here.
pub fn unlock(file: &[u8], password: &str) -> Result<Vec<u8>, Error> {
    let mut cursor = Cursor::new(file);
    let found = if file.starts_with(&compound::MARK) {
        kind::of(&mut cursor)?
    } else {
        kind::of(&mut cursor).unwrap_or(Kind::Other)
    };
    if found != Kind::Locked || !file.starts_with(&compound::MARK) {
        return Err(Error::WrongKind(found));
    }
    let mut compound = Compound::open(&mut cursor)?;
    let mut stream = |name: &str| {
        let bytes = compound.stream(name, file.len() as u64)?;
        bytes.ok_or_else(|| Error::damaged(name))
    };
    let info = stream(INFO)?;
    let package = stream(PACKAGE)?;
    let size = u32_at(&package, 0) as usize;
    let body = package.get(8..).unwrap_or_default();
    // Whole blocks, as the last one is filled up.
    let body = body.get(..body.len() / 16 * 16).unwrap_or_default();
    if u32_at(&package, 4) != 0 || size > body.len() {
        return Err(Error::damaged(PACKAGE));
    }
    let mut out = match (u16_at(&info, 0), u16_at(&info, 2)) {
        (4, 4) => agile(info.get(8..).unwrap_or_default(), &package, body, password)?,
        (2..=4, 2) => standard(&info, body, password)?,
        _ => return Err(Error::damaged(INFO)),
    };
    out.truncate(size);
    Ok(out)
}

/// Puts a `.docx`, `.xlsx` or `.pptx` under a password, as Office since 2010 does: AES with 256 bits. Whoever has forgotten it cannot open the file any more.
///
/// `random` are bytes from a good source, new for each file: whoever knows them opens the file without the password.
pub fn lock(file: &[u8], password: &str, random: &[u8; 144]) -> Result<Vec<u8>, Error> {
    let found = kind::of(&mut Cursor::new(file))?;
    let office = found.media_type().contains("officedocument") || found.has_macros();
    if !office || matches!(found, Kind::Locked) {
        return Err(Error::WrongKind(found));
    }
    let mut parts = random.as_slice();
    let mut take = |n: usize| {
        let (first, rest) = parts.split_at_checked(n).unwrap_or_default();
        parts = rest;
        first
    };
    let (data_salt, salt, input, secret, whole) =
        (take(16), take(16), take(16), take(32), take(64));
    let hash = Hash::Sha512;
    let cipher = |key: &[u8]| Cipher::new(key).ok_or_else(|| Error::damaged(INFO));
    let turned = hash.turned(salt, password, TURNS);
    let close = |purpose: [u8; 8], bytes: &[u8]| {
        let key = sized(hash.of(&[&turned, &purpose]), 32);
        Ok::<_, Error>(BASE64_STANDARD.encode(cipher(&key)?.close(bytes, salt)))
    };
    let own = cipher(secret)?;
    let mut package = (file.len() as u64).to_le_bytes().to_vec();
    package.reserve(file.len() + 16);
    for (n, part) in (0_u32..).zip(file.chunks(PIECE)) {
        let mut part = part.to_vec();
        part.resize(part.len().next_multiple_of(16), 0);
        let first = hash.of(&[data_salt, &n.to_le_bytes()]);
        package.extend(own.close(&part, &first));
    }
    let seal = |purpose: [u8; 8], bytes: &[u8]| {
        let first = hash.of(&[data_salt, &purpose]);
        BASE64_STANDARD.encode(own.close(bytes, &first))
    };
    let way = "saltSize=\"16\" blockSize=\"16\" keyBits=\"256\" hashSize=\"64\" cipherAlgorithm=\"AES\" cipherChaining=\"ChainingModeCBC\" hashAlgorithm=\"SHA512\"";
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<encryption xmlns=\"http://schemas.microsoft.com/office/2006/encryption\" xmlns:p=\"http://schemas.microsoft.com/office/2006/keyEncryptor/password\" xmlns:c=\"http://schemas.microsoft.com/office/2006/keyEncryptor/certificate\">\
         <keyData {way} saltValue=\"{}\"/><dataIntegrity encryptedHmacKey=\"{}\" encryptedHmacValue=\"{}\"/><keyEncryptors><keyEncryptor uri=\"http://schemas.microsoft.com/office/2006/keyEncryptor/password\">\
         <p:encryptedKey spinCount=\"{TURNS}\" {way} saltValue=\"{}\" encryptedVerifierHashInput=\"{}\" encryptedVerifierHashValue=\"{}\" encryptedKeyValue=\"{}\"/></keyEncryptor></keyEncryptors></encryption>",
        BASE64_STANDARD.encode(data_salt),
        seal(WHOLE_KEY, whole),
        seal(WHOLE_VALUE, &hash.sealed(whole, &package)),
        BASE64_STANDARD.encode(salt),
        close(INPUT, input)?,
        close(VALUE, &hash.of(&[input]))?,
        close(SECRET, secret)?,
    );
    let mut info = vec![4, 0, 4, 0, 0x40, 0, 0, 0];
    info.extend_from_slice(xml.as_bytes());
    Ok(compound::locked(&info, &package))
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    let two = b.get(at..at + 2).and_then(|b| b.try_into().ok());
    two.map_or(0, u16::from_le_bytes)
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    let four = b.get(at..at + 4).and_then(|b| b.try_into().ok());
    four.map_or(0, u32::from_le_bytes)
}

#[derive(Clone, Copy)]
enum Hash {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    fn of(self, parts: &[&[u8]]) -> Vec<u8> {
        fn all<D: Digest>(parts: &[&[u8]]) -> Vec<u8> {
            let mut hash = D::new();
            for part in parts {
                hash.update(part);
            }
            hash.finalize().to_vec()
        }
        match self {
            Self::Sha1 => all::<Sha1>(parts),
            Self::Sha256 => all::<Sha256>(parts),
            Self::Sha384 => all::<Sha384>(parts),
            Self::Sha512 => all::<Sha512>(parts),
        }
    }

    /// HMAC (RFC 2104).
    fn sealed(self, key: &[u8], bytes: &[u8]) -> Vec<u8> {
        let size = match self {
            Self::Sha1 | Self::Sha256 => 64,
            Self::Sha384 | Self::Sha512 => 128,
        };
        let long = (key.len() > size).then(|| self.of(&[key]));
        let key = long.as_deref().unwrap_or(key);
        let mixed = |with: u8| {
            let mut block = vec![with; size];
            for (b, x) in block.iter_mut().zip(key) {
                *b ^= x;
            }
            block
        };
        let inner = self.of(&[&mixed(0x36), bytes]);
        self.of(&[&mixed(0x5C), &inner])
    }

    /// How many bytes it gives.
    fn size(self) -> usize {
        match self {
            Self::Sha1 => 20,
            Self::Sha256 => 32,
            Self::Sha384 => 48,
            Self::Sha512 => 64,
        }
    }

    /// Hashes the password, and what comes of it again and again.
    fn turned(self, salt: &[u8], password: &str, turns: u32) -> Vec<u8> {
        let password: Vec<u8> = password.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut hash = self.of(&[salt, &password]);
        for n in 0..turns {
            hash = self.of(&[&n.to_le_bytes(), &hash]);
        }
        hash
    }
}

enum Cipher {
    A128(Aes128),
    A192(Aes192),
    A256(Aes256),
}

impl Cipher {
    fn new(key: &[u8]) -> Option<Self> {
        Some(match key.len() {
            16 => Self::A128(Aes128::new_from_slice(key).ok()?),
            24 => Self::A192(Aes192::new_from_slice(key).ok()?),
            32 => Self::A256(Aes256::new_from_slice(key).ok()?),
            _ => return None,
        })
    }

    /// Opens whole blocks; `chain` is what the first is mixed with, and `None` if none is.
    fn open(&self, bytes: &[u8], chain: Option<&[u8]>) -> Vec<u8> {
        let mut out = bytes.to_vec();
        let (blocks, _) = out.as_chunks_mut::<16>();
        // Many blocks are opened at once.
        let blocks = Block::cast_slice_from_core_mut(blocks);
        match self {
            Self::A128(c) => c.decrypt_blocks(blocks),
            Self::A192(c) => c.decrypt_blocks(blocks),
            Self::A256(c) => c.decrypt_blocks(blocks),
        }
        if let Some(chain) = chain {
            let before = chain.iter().take(16).chain(bytes);
            for (b, x) in out.iter_mut().zip(before) {
                *b ^= x;
            }
        }
        out
    }

    /// Closes whole blocks, each mixed with the one before.
    fn close(&self, bytes: &[u8], first: &[u8]) -> Vec<u8> {
        let mut out = bytes.to_vec();
        let mut before = [0; 16];
        for (to, from) in before.iter_mut().zip(first) {
            *to = *from;
        }
        for block in out.as_chunks_mut::<16>().0 {
            for (b, x) in block.iter_mut().zip(before) {
                *b ^= x;
            }
            for one in Block::cast_slice_from_core_mut(std::slice::from_mut(block)) {
                match self {
                    Self::A128(c) => c.encrypt_block(one),
                    Self::A192(c) => c.encrypt_block(one),
                    Self::A256(c) => c.encrypt_block(one),
                }
            }
            before = *block;
        }
        out
    }
}

/// Cut to a size, or filled up with 0x36.
fn sized(mut bytes: Vec<u8>, size: usize) -> Vec<u8> {
    bytes.resize(size, 0x36);
    bytes
}

/// How something is encrypted.
struct Way {
    hash: Hash,
    /// Bytes of the key.
    key: usize,
    salt: Vec<u8>,
}

impl Way {
    fn read(tag: Tag<'_>) -> Option<Self> {
        let get = |name: &[u8]| tag.text(name).unwrap_or_default();
        let hash = match get(b"hashAlgorithm").as_str() {
            "SHA1" | "SHA-1" => Hash::Sha1,
            "SHA256" | "SHA-256" => Hash::Sha256,
            "SHA384" | "SHA-384" => Hash::Sha384,
            "SHA512" | "SHA-512" => Hash::Sha512,
            _ => return None,
        };
        let known = get(b"cipherAlgorithm") == "AES" && get(b"cipherChaining") == "ChainingModeCBC";
        let key = tag.number(b"keyBits")? as usize / 8;
        let salt = BASE64_STANDARD.decode(get(b"saltValue")).ok()?;
        let good = known && matches!(key, 16 | 24 | 32) && (1..=64).contains(&salt.len());
        good.then_some(Self { hash, key, salt })
    }
}

/// Since Office 2010: described in XML.
fn agile(info: &[u8], package: &[u8], body: &[u8], password: &str) -> Result<Vec<u8>, Error> {
    let broken = || Error::damaged(INFO);
    let tree = Tree::parse(info.to_vec()).ok_or_else(broken)?;
    let find = |name: &[u8]| {
        let id = tree.all(0).into_iter().find(|n| tree.local(*n) == name);
        id.map(|id| tree.tag(id)).ok_or_else(broken)
    };
    let data = Way::read(find(b"keyData")?).ok_or_else(broken)?;
    let tag = find(b"encryptedKey")?;
    let way = Way::read(tag).ok_or_else(broken)?;
    let turns = tag.number(b"spinCount").ok_or_else(broken)?;
    if turns > MOST_TURNS {
        return Err(Error::TooLarge(Limit::Turns));
    }
    let turned = way.hash.turned(&way.salt, password, turns);
    let open = |purpose: [u8; 8], name: &[u8]| {
        let bytes = tag.text(name).and_then(|t| BASE64_STANDARD.decode(t).ok());
        let key = sized(way.hash.of(&[&turned, &purpose]), way.key);
        let cipher = Cipher::new(&key).ok_or_else(broken)?;
        let first = sized(way.salt.clone(), 16);
        Ok::<_, Error>(cipher.open(&bytes.ok_or_else(broken)?, Some(&first)))
    };
    let input = open(INPUT, b"encryptedVerifierHashInput")?;
    let value = open(VALUE, b"encryptedVerifierHashValue")?;
    let input = input.get(..way.salt.len()).ok_or_else(broken)?;
    let want = way.hash.of(&[input]);
    if value.get(..want.len()) != Some(&*want) {
        return Err(Error::Password);
    }
    let secret = open(SECRET, b"encryptedKeyValue")?;
    let secret = secret.get(..data.key).ok_or_else(broken)?;
    let cipher = Cipher::new(secret).ok_or_else(broken)?;
    // Whoever changed the file without the password could not have changed this to fit.
    let whole = find(b"dataIntegrity")?;
    let open = |purpose: [u8; 8], name: &[u8]| {
        let bytes = whole
            .text(name)
            .and_then(|t| BASE64_STANDARD.decode(t).ok());
        let first = sized(data.hash.of(&[&data.salt, &purpose]), 16);
        let mut bytes = cipher.open(&bytes.ok_or_else(broken)?, Some(&first));
        bytes.truncate(data.hash.size());
        Ok::<_, Error>(bytes)
    };
    let key = open(WHOLE_KEY, b"encryptedHmacKey")?;
    if open(WHOLE_VALUE, b"encryptedHmacValue")? != data.hash.sealed(&key, package) {
        return Err(Error::damaged(PACKAGE));
    }
    let mut out = Vec::with_capacity(body.len());
    for (n, part) in (0_u32..).zip(body.chunks(PIECE)) {
        let first = sized(data.hash.of(&[&data.salt, &n.to_le_bytes()]), 16);
        out.extend(cipher.open(part, Some(&first)));
    }
    Ok(out)
}

/// Of Office 2007.
fn standard(info: &[u8], body: &[u8], password: &str) -> Result<Vec<u8>, Error> {
    let broken = || Error::damaged(INFO);
    let head = u32_at(info, 8) as usize;
    let size = u32_at(info, 28) as usize / 8;
    // AES of any size, with SHA-1.
    if !matches!(u32_at(info, 20), 0x660E..=0x6610) || !matches!(u32_at(info, 24), 0 | 0x8004) {
        return Err(broken());
    }
    let check = info
        .get(12_usize.saturating_add(head)..)
        .ok_or_else(broken)?;
    let part = |from: usize, to: usize| check.get(from..to).ok_or_else(broken);
    let (salt, input, value) = (part(4, 20)?, part(20, 36)?, part(40, 72)?);
    let turned = Hash::Sha1.turned(salt, password, 50_000);
    let last = Hash::Sha1.of(&[&turned, &0_u32.to_le_bytes()]);
    let mixed = |with: u8| {
        let mut block = [with; 64];
        for (b, x) in block.iter_mut().zip(&last) {
            *b ^= x;
        }
        Hash::Sha1.of(&[&block])
    };
    let mut key = mixed(0x36);
    key.extend(mixed(0x5C));
    key.truncate(size);
    let cipher = Cipher::new(&key).ok_or_else(broken)?;
    let want = Hash::Sha1.of(&[&cipher.open(input, None)]);
    if cipher.open(value, None).get(..want.len()) != Some(&*want) {
        return Err(Error::Password);
    }
    Ok(cipher.open(body, None))
}
