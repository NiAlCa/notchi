//! Cifrado local con Windows DPAPI (`CryptProtectData` / `CryptUnprotectData`),
//! atado al usuario actual de Windows. Se usa para proteger `clipboard.json`
//! en disco con una cabecera mágica (`NCDP1\n`) que permite leer también
//! archivos antiguos en texto plano.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

/// Cabecera de un archivo cifrado con DPAPI por Notchi.
const MAGIC: &[u8] = b"NCDP1\n";

/// Cifra `plain` con DPAPI y antepone `MAGIC`.
pub fn protect(plain: &[u8]) -> Result<Vec<u8>, String> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(plain.len()).map_err(|_| "data too large".to_string())?,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    let ok = unsafe { CryptProtectData(&input, PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output) };
    if let Err(e) = ok {
        return Err(format!("CryptProtectData: {e}"));
    }
    let slice = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) };
    let mut out = Vec::with_capacity(MAGIC.len() + slice.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(slice);
    unsafe {
        let _ = LocalFree(HLOCAL(output.pbData as *mut _));
    }
    Ok(out)
}

/// Si `raw` empieza por `MAGIC`, lo descifra con DPAPI. Si no, devuelve
/// `Ok(None)` para que el llamante lo lea como JSON en texto plano.
pub fn unprotect_if_encrypted(raw: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let Some(cipher) = raw.strip_prefix(MAGIC) else {
        return Ok(None);
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(cipher.len()).map_err(|_| "data too large".to_string())?,
        pbData: cipher.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    let ok = unsafe { CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output) };
    if let Err(e) = ok {
        return Err(format!("CryptUnprotectData: {e}"));
    }
    let slice = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) };
    let plain = slice.to_vec();
    unsafe {
        let _ = LocalFree(HLOCAL(output.pbData as *mut _));
    }
    Ok(Some(plain))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_with_dpapi() {
        let secret = br#"{"hello":"mundo"}"#;
        let enc = protect(secret).unwrap();
        assert!(enc.starts_with(MAGIC));
        assert_ne!(&enc[MAGIC.len()..], secret);
        let dec = unprotect_if_encrypted(&enc).unwrap().unwrap();
        assert_eq!(dec, secret);
    }

    #[test]
    fn plain_json_passes_through() {
        let plain = br#"{"version":1,"items":[]}"#;
        assert_eq!(unprotect_if_encrypted(plain).unwrap(), None);
    }
}
