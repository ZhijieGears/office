/// At most so wide, and at most so high.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Size {
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    Png,
    Jpeg,
    Gif,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
            Self::Gif => "gif",
        }
    }
}

/// What a picture says of itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    pub format: Format,
    /// As large as it wants to be, in units of Office files.
    pub width: f64,
    pub height: f64,
}

const INCH: f64 = 914_400.0;
const USUAL: f64 = 96.0;

fn be16(b: &[u8], at: usize) -> Option<u32> {
    let two: [u8; 2] = b.get(at..at + 2)?.try_into().ok()?;
    Some(u16::from_be_bytes(two).into())
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    let four: [u8; 4] = b.get(at..at + 4)?.try_into().ok()?;
    Some(u32::from_be_bytes(four))
}

impl Look {
    /// None where it is no picture of these three formats.
    pub fn of(bytes: &[u8]) -> Option<Self> {
        let (format, width, height, dots) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            (Format::Png, be32(bytes, 16)?, be32(bytes, 20)?, png(bytes))
        } else if bytes.starts_with(b"GIF8") {
            let le = |at| Some(be16(bytes, at)?.swap_bytes() >> 16);
            (Format::Gif, le(6)?, le(8)?, None)
        } else if bytes.starts_with(b"\xFF\xD8\xFF") {
            let (width, height, dots) = jpeg(bytes)?;
            (Format::Jpeg, width, height, dots)
        } else {
            return None;
        };
        if width == 0 || height == 0 {
            return None;
        }
        let dots = dots.filter(|d| (30.0..=2400.0).contains(d));
        let scale = INCH / dots.unwrap_or(USUAL);
        Some(Self {
            format,
            width: f64::from(width) * scale,
            height: f64::from(height) * scale,
        })
    }

    /// How large it is shown: as asked for, never larger than the room there is, never distorted.
    pub fn fit(&self, size: Size, room: Size) -> (u32, u32) {
        let ratio = |most: Option<u32>, is: f64| most.map(|m| f64::from(m) / is);
        let asked = [
            ratio(size.width, self.width),
            ratio(size.height, self.height),
        ];
        let asked = asked.into_iter().flatten().fold(f64::INFINITY, f64::min);
        let scale = if asked.is_finite() {
            asked
        } else {
            let room = [
                ratio(room.width, self.width),
                ratio(room.height, self.height),
            ];
            room.into_iter().flatten().fold(1.0, f64::min)
        };
        let units = |n: f64| (n * scale).round().clamp(1.0, 2e9) as u32;
        (units(self.width), units(self.height))
    }
}

const RELATIONS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// The picture itself, as Word and Excel both have it, behind what names it.
pub(crate) fn blip(prefix: &str, id: &str, width: u32, height: u32) -> String {
    format!(
        "<{prefix}:blipFill><a:blip xmlns:r=\"{RELATIONS}\" r:embed=\"{id}\"/><a:stretch><a:fillRect/></a:stretch></{prefix}:blipFill>\
         <{prefix}:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{width}\" cy=\"{height}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></{prefix}:spPr>"
    )
}

/// Dots per inch, where they are said before the picture itself.
fn png(bytes: &[u8]) -> Option<f64> {
    let mut at = 8;
    loop {
        let len = be32(bytes, at)? as usize;
        match bytes.get(at + 4..at + 8)? {
            b"pHYs" => {
                let metres = bytes.get(at + 16) == Some(&1);
                let dots = f64::from(be32(bytes, at + 8)?) * 0.0254;
                return metres.then_some(dots.round());
            }
            b"IDAT" => return None,
            _ => at = at.checked_add(len)?.checked_add(12)?,
        }
    }
}

fn jpeg(bytes: &[u8]) -> Option<(u32, u32, Option<f64>)> {
    let mut dots = None;
    let mut at = 2;
    loop {
        if bytes.get(at)? != &0xFF {
            return None;
        }
        let kind = *bytes.get(at + 1)?;
        match kind {
            0xFF => at += 1,
            0x01 | 0xD0..=0xD8 => at += 2,
            // The sizes stand at the beginning of the frame, of whatever sort.
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => {
                return Some((be16(bytes, at + 7)?, be16(bytes, at + 5)?, dots));
            }
            0xD9 | 0xDA => return None,
            _ => {
                if kind == 0xE0 && bytes.get(at + 4..at + 9) == Some(b"JFIF\0") {
                    let density = f64::from(be16(bytes, at + 12)?);
                    dots = match bytes.get(at + 11)? {
                        1 => Some(density),
                        2 => Some((density * 2.54).round()),
                        _ => None,
                    };
                }
                at += 2 + be16(bytes, at + 2)? as usize;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_say_how_large_they_are() {
        let mut png =
            b"\x89PNG\r\n\x1a\n\0\0\0\x0DIHDR\0\0\0\x60\0\0\0\x30\x08\x02\0\0\0crc.".to_vec();
        let plain = Look::of(&png).unwrap();
        assert_eq!((plain.width, plain.height), (INCH, INCH / 2.0));
        // 7559 dots a metre are 192 an inch.
        png.extend(b"\0\0\0\x09pHYs\0\0\x1D\x87\0\0\x1D\x87\x01crc.");
        assert_eq!(Look::of(&png).unwrap().width, INCH / 2.0);
        let gif = Look::of(b"GIF89a\x60\0\xC0\0").unwrap();
        assert_eq!((gif.width, gif.height), (INCH, INCH * 2.0));
        let jpeg = b"\xFF\xD8\xFF\xE0\0\x10JFIF\0\x01\x01\x01\0\x48\0\x48\0\0\xFF\xC2\0\x11\x08\0\x24\0\x48\x03";
        let jpeg = Look::of(jpeg).unwrap();
        assert_eq!(
            (jpeg.format, jpeg.width, jpeg.height),
            (Format::Jpeg, INCH, INCH / 2.0)
        );
        for bad in [
            &b"BM"[..],
            b"\x89PNG\r\n\x1a\n",
            b"\xFF\xD8\xFF\xD9",
            b"GIF89a\0\0\0\0",
            b"",
        ] {
            assert_eq!(Look::of(bad), None);
        }
    }

    #[test]
    fn a_picture_is_never_distorted() {
        let look = Look {
            format: Format::Png,
            width: 4000.0,
            height: 2000.0,
        };
        let size = |width, height| Size { width, height };
        let none = Size::default();
        assert_eq!(look.fit(none, none), (4000, 2000));
        assert_eq!(look.fit(none, size(Some(1000), None)), (1000, 500));
        assert_eq!(look.fit(none, size(Some(9000), Some(9000))), (4000, 2000));
        assert_eq!(
            look.fit(size(Some(8000), None), size(Some(1000), None)),
            (8000, 4000)
        );
        assert_eq!(look.fit(size(Some(8000), Some(1000)), none), (2000, 1000));
    }
}
