//! Minimal BER-TLV decoder for GSMA SGP.22 / SAIP profile packages.
//!
//! The decoder keeps the raw value bytes and, for constructed tags, a parsed
//! child list. Unrecognised or malformed constructed content is retained as a
//! leaf instead of failing the whole parse, so a profile can still be inspected
//! when a future ASN.1 module introduces new tags.

use crate::error::EsimError;

/// A single BER-TLV node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tlv<'a> {
    /// Full tag value, high-tag-number form collapsed into a `u32`
    /// (for example `0x9f4a`).
    pub tag: u32,
    /// Raw value octets (for constructed nodes this is the encoded children).
    pub value: &'a [u8],
    /// Decoded children when the tag is constructed and well formed.
    pub children: Vec<Tlv<'a>>,
}

impl<'a> Tlv<'a> {
    pub fn constructed(&self) -> bool {
        self.tag & 0x20 != 0
    }

    pub fn tag_class(&self) -> u8 {
        (self.tag >> 6) as u8 & 0x03
    }

    pub fn tag_number(&self) -> u32 {
        self.tag & 0x1f
    }

    /// First direct child with the requested tag.
    pub fn child(&self, tag: u32) -> Option<&Tlv<'a>> {
        self.children.iter().find(|node| node.tag == tag)
    }

    /// All direct children with the requested tag.
    pub fn children_with(&self, tag: u32) -> impl Iterator<Item = &Tlv<'a>> {
        self.children.iter().filter(move |node| node.tag == tag)
    }

    /// Depth-first search for the first descendant with the requested tag.
    pub fn find(&self, tag: u32) -> Option<&Tlv<'a>> {
        if self.tag == tag {
            return Some(self);
        }
        for child in &self.children {
            if let Some(found) = child.find(tag) {
                return Some(found);
            }
        }
        None
    }

    /// Depth-first search for all descendants with the requested tag.
    pub fn find_all<'s>(&'s self, tag: u32, out: &mut Vec<&'s Tlv<'a>>) {
        if self.tag == tag {
            out.push(self);
        }
        for child in &self.children {
            child.find_all(tag, out);
        }
    }
}

/// Parse a complete buffer as a sequence of TLVs.
pub fn parse_all(input: &[u8]) -> Result<Vec<Tlv<'_>>, EsimError> {
    let mut offset = 0;
    let mut out = Vec::new();
    while offset < input.len() {
        let (node, next) = parse_one(input, offset)?;
        out.push(node);
        offset = next;
    }
    Ok(out)
}

/// Parse one TLV starting at `offset`, returning the node and the offset just
/// past its value.
pub fn parse_one(input: &[u8], offset: usize) -> Result<(Tlv<'_>, usize), EsimError> {
    if offset >= input.len() {
        return Err(EsimError::Truncated("TLV tag"));
    }

    let mut cursor = offset;
    let first = input[cursor];
    cursor += 1;
    let mut tag = first as u32;
    if first & 0x1f == 0x1f {
        tag = 0;
        let mut shift = 0;
        loop {
            if cursor >= input.len() || shift > 28 {
                return Err(EsimError::Truncated("high-tag-number TLV"));
            }
            let byte = input[cursor];
            cursor += 1;
            tag |= ((byte & 0x7f) as u32) << shift;
            if byte & 0x80 == 0 {
                break;
            }
            shift += 7;
        }
        tag |= first as u32 & 0xe0;
    }

    if cursor >= input.len() {
        return Err(EsimError::Truncated("TLV length"));
    }
    let length_byte = input[cursor];
    cursor += 1;
    let (length, indefinite) = if length_byte < 0x80 {
        (length_byte as usize, false)
    } else if length_byte == 0x80 {
        (0usize, true)
    } else {
        let count = (length_byte & 0x7f) as usize;
        if count > 4 || cursor + count > input.len() {
            return Err(EsimError::BadLength);
        }
        let mut value = 0usize;
        for _ in 0..count {
            value = (value << 8) | input[cursor] as usize;
            cursor += 1;
        }
        (value, false)
    };

    let value_start = cursor;
    let end = if indefinite {
        // BER indefinite length: value ends at the first EOC (00 00).
        let mut scan = cursor;
        loop {
            if scan + 2 > input.len() {
                return Err(EsimError::Truncated("indefinite TLV value"));
            }
            if input[scan] == 0x00 && input[scan + 1] == 0x00 {
                let value = &input[value_start..scan];
                let node = make_node(tag, value, true);
                return Ok((node, scan + 2));
            }
            scan += 1;
        }
    } else {
        let end = value_start
            .checked_add(length)
            .ok_or(EsimError::BadLength)?;
        if end > input.len() {
            return Err(EsimError::Truncated("TLV value"));
        }
        end
    };

    let value = &input[value_start..end];
    let node = make_node(tag, value, false);
    Ok((node, end))
}

fn make_node(tag: u32, value: &[u8], indefinite: bool) -> Tlv<'_> {
    let constructed = tag & 0x20 != 0;
    let children = if constructed {
        // An indefinite value still carries its EOC-free payload in `value`.
        parse_all(value).unwrap_or_default()
    } else {
        Vec::new()
    };
    let _ = indefinite;
    Tlv {
        tag,
        value,
        children,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_short_and_long_lengths() {
        let bytes = [
            0x80, 0x01, 0x02, 0x82, 0x01, 0x00, 0x81, 0x04, 0xde, 0xad, 0xbe, 0xef,
        ];
        let tlv = parse_all(&bytes).unwrap();
        assert_eq!(tlv.len(), 3);
        assert_eq!(tlv[0].tag, 0x80);
        assert_eq!(tlv[0].value, &[0x02]);
        assert_eq!(tlv[2].value, &[0xde, 0xad, 0xbe, 0xef]);
    }

    #[test]
    fn parses_high_tag_number() {
        let bytes = [0xbf, 0x4a, 0x03, 0x01, 0x02, 0x03];
        let tlv = parse_all(&bytes).unwrap();
        assert_eq!(tlv[0].tag, 0xea);
        assert!(tlv[0].constructed());
        assert_eq!(tlv[0].value, &[1, 2, 3]);
    }

    #[test]
    fn nested_constructed() {
        let bytes = [0xa0, 0x06, 0x80, 0x01, 0x01, 0x81, 0x01, 0x02];
        let tlv = parse_all(&bytes).unwrap();
        assert_eq!(tlv[0].children.len(), 2);
        assert_eq!(tlv[0].child(0x81).unwrap().value, &[0x02]);
    }

    #[test]
    fn indefinite_length() {
        let bytes = [0x30, 0x80, 0x80, 0x01, 0x01, 0x00, 0x00];
        let tlv = parse_all(&bytes).unwrap();
        assert_eq!(tlv[0].value, &[0x80, 0x01, 0x01]);
        assert_eq!(tlv[0].children.len(), 1);
    }
}
