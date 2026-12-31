//! The cursor T3 sends back for the next page: how far the last page reached, and what list it was
//! a page of.
//!
//! It is not a secret, and it is not a permission: every page is read under the same grant, so a
//! cursor somebody made by hand reads nothing that a first page would not. The digest in it catches
//! one that was cut, altered or used with another list.

use data_encoding::BASE64URL_NOPAD;
use sha2::{Digest, Sha256};

/// Changes when the bytes below do.
const FORMAT: u8 = 1;
const DIGEST: usize = 16;
const LENGTH: usize = 1 + 4 + DIGEST;

/// The cursor of the page that starts `offset` entries into `list`. `list` describes the list:
/// two lists that hold other entries, or hold them in another order, have other descriptions.
pub fn write(list: &str, offset: usize) -> Option<String> {
    let offset = u32::try_from(offset).ok()?;
    Some(BASE64URL_NOPAD.encode(&bytes(list, offset)))
}

/// Where the page starts, if this is a cursor for `list`.
///
/// ```
/// use ikigai_t3_adapter::cursor::{read, write};
/// let cursor = write("a list", 50).unwrap();
/// assert_eq!(cursor.len(), 28);
/// assert_eq!(read("a list", &cursor), Some(50));
/// assert_eq!(read("another list", &cursor), None);
/// ```
pub fn read(list: &str, cursor: &str) -> Option<usize> {
    // Before anything is decoded, because a cursor may arrive in any length.
    if cursor.len() != BASE64URL_NOPAD.encode_len(LENGTH) {
        return None;
    }
    let sent = BASE64URL_NOPAD.decode(cursor.as_bytes()).ok()?;
    let offset = u32::from_be_bytes(sent.get(1..5)?.try_into().ok()?);
    (sent == bytes(list, offset)).then_some(offset as usize)
}

/// The format of a cursor that names an entry, such as the comment a page of older ones ends
/// before, instead of counting entries.
const NAMED: u8 = 2;

/// The longest name a cursor carries. A comment's IRI is about 100 bytes.
const MAX_NAME: usize = 1024;

/// The cursor of the page that ends before the entry `name` of `list`.
///
/// ```
/// use ikigai_t3_adapter::cursor::{read_name, write_name};
/// let cursor = write_name("a list", "urn:iki:ledger:a:comment:1").unwrap();
/// assert_eq!(read_name("a list", &cursor).as_deref(), Some("urn:iki:ledger:a:comment:1"));
/// assert_eq!(read_name("another list", &cursor), None);
/// ```
pub fn write_name(list: &str, name: &str) -> Option<String> {
    (name.len() <= MAX_NAME).then(|| BASE64URL_NOPAD.encode(&named(list, name.as_bytes())))
}

/// The entry a page ends before, if this is a cursor for `list` that names one.
pub fn read_name(list: &str, cursor: &str) -> Option<String> {
    // Before anything is decoded, because a cursor may arrive in any length.
    if cursor.len() > BASE64URL_NOPAD.encode_len(1 + MAX_NAME + DIGEST) {
        return None;
    }
    let sent = BASE64URL_NOPAD.decode(cursor.as_bytes()).ok()?;
    if sent.len() < 1 + DIGEST || sent[0] != NAMED {
        return None;
    }
    let name = &sent[1..sent.len() - DIGEST];
    if sent != named(list, name) {
        return None;
    }
    String::from_utf8(name.to_vec()).ok()
}

fn named(list: &str, name: &[u8]) -> Vec<u8> {
    let mut bytes = vec![NAMED];
    bytes.extend(name);
    let digest = Sha256::new()
        .chain_update(b"ikigai-t3-adapter cursor")
        .chain_update(&bytes)
        .chain_update(list)
        .finalize();
    bytes.extend(&digest[..DIGEST]);
    bytes
}

fn bytes(list: &str, offset: u32) -> Vec<u8> {
    let mut bytes = vec![FORMAT];
    bytes.extend(offset.to_be_bytes());
    let digest = Sha256::new()
        .chain_update(b"ikigai-t3-adapter cursor")
        .chain_update(&bytes)
        .chain_update(list)
        .finalize();
    bytes.extend(&digest[..DIGEST]);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_cursor_is_no_cursor() {
        let cursor = write("a list", 50).unwrap();
        for at in 0..cursor.len() {
            let mut changed = cursor.clone().into_bytes();
            changed[at] = if changed[at] == b'B' { b'C' } else { b'B' };
            let changed = String::from_utf8(changed).unwrap();
            assert_eq!(read("a list", &changed), None, "{at}");
            assert_eq!(read("a list", &cursor[..at]), None, "{at}");
        }
        for other in ["", "50", &format!("{cursor}="), &"A".repeat(100_000), "é"] {
            assert_eq!(read("a list", other), None);
        }
        assert_eq!(write("a list", 1 << 33), None);
    }

    #[test]
    fn a_changed_named_cursor_is_no_cursor() {
        let cursor = write_name("a list", "urn:iki:ledger:a:comment:7").unwrap();
        for at in 0..cursor.len() {
            let mut changed = cursor.clone().into_bytes();
            changed[at] = if changed[at] == b'B' { b'C' } else { b'B' };
            let changed = String::from_utf8(changed).unwrap();
            assert_eq!(read_name("a list", &changed), None, "{at}");
            assert_eq!(read_name("a list", &cursor[..at]), None, "{at}");
        }
        // The two kinds are never read as each other.
        let counted = write("a list", 50).unwrap();
        assert_eq!(read_name("a list", &counted), None);
        assert_eq!(read("a list", &cursor), None);
        assert_eq!(write_name("a list", &"a".repeat(MAX_NAME + 1)), None);
        assert_eq!(read_name("a list", &"A".repeat(100_000)), None);
    }
}
