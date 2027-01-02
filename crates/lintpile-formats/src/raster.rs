//! Raw Netpbm pixmaps. A generic `P6` match is not evidence of a raster.
//! See <https://netpbm.sourceforge.net/doc/ppm.html>.
use crate::{Extent, Gap};

/// Header evidence only. Do not allocate an image or claim valid samples.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RawPixmap {
    offset: usize,
    minimum: u64,
    total: Option<u64>,
}

impl RawPixmap {
    /// Offset after exactly one separator. Even LF or space may be a sample.
    pub fn raster_start(self) -> usize {
        self.offset
    }

    pub fn extent(self) -> Extent {
        Extent::compare(self.total, self.minimum)
    }

    /// Test only the raw pixel layout, without consulting the magic catalog.
    /// At most the first 8 KiB are inspected, even for an unterminated comment.
    pub fn probe(bytes: &[u8], total: Option<u64>) -> Result<Self, Gap> {
        let bytes = crate::sample(Some(bytes), total)?;
        let head = bytes.get(..crate::identify::PREFIX_LIMIT).unwrap_or(bytes);
        let mut rest = head.strip_prefix(b"P6").ok_or(Gap::Unrecognized)?;
        let width = number(&mut rest)?;
        let height = number(&mut rest)?;
        let sample_bytes = match number(&mut rest)? {
            1..=255 => 1,
            256..=65535 => 2,
            _ => return Err(Gap::Unrecognized),
        };
        if !space(*rest.first().ok_or(Gap::Insufficient)?) {
            return Err(Gap::Unrecognized);
        }
        let offset = head.len() - rest.len() + 1;
        let minimum = width
            .checked_mul(height)
            .and_then(|pixels| pixels.checked_mul(3 * sample_bytes))
            .and_then(|size| size.checked_add(offset as u64))
            .ok_or(Gap::Unrecognized)?;
        Ok(Self {
            offset,
            minimum,
            total,
        })
    }
}

fn space(b: u8) -> bool {
    b.is_ascii_whitespace() || b == 0x0b
}

fn number(rest: &mut &[u8]) -> Result<u64, Gap> {
    let before = rest.len();
    loop {
        match *rest.first().ok_or(Gap::Insufficient)? {
            b'#' => {
                let end = rest
                    .iter()
                    .position(|b| matches!(b, b'\r' | b'\n'))
                    .ok_or(Gap::Insufficient)?;
                *rest = &rest[end..];
            }
            b if space(b) => *rest = &rest[1..],
            _ => break,
        }
    }
    if rest.len() == before {
        return Err(Gap::Unrecognized);
    }
    let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
    let (token, tail) = rest.split_at(digits);
    *rest = tail;
    std::str::from_utf8(token)
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|&n| n != 0)
        .ok_or(Gap::Unrecognized)
}
