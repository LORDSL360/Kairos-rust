//! SHA-256 and random bytes from Windows (bcrypt).
use windows::Win32::Security::Cryptography::*;
use windows::core::{Error, Result};

/// A running SHA-256: `update` as the bytes come, `finish` for the digest.
pub struct Sha256(BCRYPT_HASH_HANDLE);
unsafe impl Send for Sha256 {}
impl Sha256 {
    pub fn new() -> Result<Sha256> {
        let mut h = BCRYPT_HASH_HANDLE::default();
        unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut h, None, None, 0) }.ok()?;
        Ok(Sha256(h))
    }
    pub fn update(&mut self, bytes: &[u8]) {
        for part in bytes.chunks(1 << 30) { unsafe { let _ = BCryptHashData(self.0, part, 0); } }
    }
    pub fn finish(self) -> Result<[u8; 32]> {
        let mut out = [0; 32];
        unsafe { BCryptFinishHash(self.0, &mut out, 0) }.ok()?;
        Ok(out)
    }
}
impl Drop for Sha256 { fn drop(&mut self) { unsafe { let _ = BCryptDestroyHash(self.0); } } }

pub fn sha256(bytes: &[u8]) -> Result<[u8; 32]> {
    let mut h = Sha256::new()?;
    h.update(bytes);
    h.finish()
}
/// Lower-case hexadecimal.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().flat_map(|b| [b >> 4, b & 15]).map(|n| char::from_digit(n as u32, 16).unwrap_or('0')).collect()
}
/// Unguessable bytes (keys, one-time addresses).
pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0; N];
    let s = unsafe { BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if s.is_ok() { Ok(b) } else { Err(Error::from(s.to_hresult())) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_digest() {
        assert_eq!(hex(&sha256(b"abc").unwrap()), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_ne!(random::<16>().unwrap(), random::<16>().unwrap());
    }
}
