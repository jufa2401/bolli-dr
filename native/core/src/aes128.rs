//! HLS AES-128 (`#EXT-X-KEY:METHOD=AES-128`): AES-128-CBC with PKCS7 padding over a whole segment. Used by the TV's
//! decrypting proxy (`hlsproxy`) and by the scrub previews (`thumbs`), which fetch single I-frame entries of
//! DR's encrypted titles. The IV rules (the key line's IV, else the media sequence number) are in `hls`.

use aes::Aes128;
use cbc::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};

/// AES-128-CBC with PKCS7 padding, in place: the plain bytes
pub fn decrypt(key: &[u8; 16], iv: &[u8; 16], mut data: Vec<u8>) -> Result<Vec<u8>, String> {
    if data.is_empty() || data.len() % 16 != 0 {
        return Err(format!("encrypted length {} is not a multiple of 16", data.len()));
    }
    let plain = cbc::Decryptor::<Aes128>::new(key.into(), iv.into())
        .decrypt_padded_mut::<Pkcs7>(&mut data)
        .map_err(|_| "bad padding (wrong key or IV)".to_string())?
        .len();
    data.truncate(plain);
    Ok(data)
}
