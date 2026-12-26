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
}
