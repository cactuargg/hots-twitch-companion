//! Windows per-user DPAPI. The JSON inside tokens.dpapi is shared with the Go client.
use anyhow::{anyhow, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use zeroize::{Zeroize, Zeroizing};

#[derive(Deserialize, Serialize)]
pub(super) struct Token {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_in: i64,
    #[serde(default, rename = "savedAt")]
    pub saved_at: i64, // Unix seconds, unlike Prediction timestamps.
}

impl Drop for Token {
    fn drop(&mut self) {
        self.access_token.zeroize();
        self.refresh_token.zeroize();
    }
}

impl Token {
    pub fn check(&self) -> Result<()> {
        ensure!(
            !self.access_token.trim().is_empty()
                && !self.refresh_token.trim().is_empty()
                && self.expires_in > 0,
            "Incomplete Twitch authorization. Connect Twitch again"
        );
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Option<Self>> {
        let encrypted = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).context("Cannot read the Twitch profile"),
        };
        let plain = dpapi(&encrypted, false)?;
        let token: Self = serde_json::from_slice(&plain)
            .map_err(|_| anyhow!("Invalid protected Twitch profile"))?;
        token.check()?;
        Ok(Some(token))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        self.check()?;
        let plain = Zeroizing::new(serde_json::to_vec(self)?);
        let encrypted = dpapi(&plain, true)?;
        crate::save_bytes(path, &encrypted).context("Cannot save the protected Twitch profile")
    }
}

#[cfg(not(windows))]
fn dpapi(_: &[u8], _: bool) -> Result<Zeroizing<Vec<u8>>> {
    anyhow::bail!("Windows DPAPI is required to store Twitch credentials")
}

#[cfg(windows)]
fn dpapi(input: &[u8], protect: bool) -> Result<Zeroizing<Vec<u8>>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    };
    ensure!(!input.is_empty(), "Empty Twitch profile");
    let src = CRYPT_INTEGER_BLOB {
        cbData: input.len().try_into()?,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut dst = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: DPAPI reads src only for this call and allocates dst with LocalAlloc.
    // No optional entropy, prompt or machine key, matching the existing profile.
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &src,
                null(),
                null(),
                null_mut(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut dst,
            )
        } else {
            CryptUnprotectData(
                &src,
                null_mut(),
                null(),
                null_mut(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut dst,
            )
        }
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error()).context("Windows DPAPI failed");
    }
    ensure!(!dst.pbData.is_null(), "Windows DPAPI returned no data");
    // SAFETY: a successful call transfers one buffer of cbData bytes. Copy,
    // clear and free it before any fallible operation. The copy wipes on drop.
    let output = unsafe {
        let bytes = std::slice::from_raw_parts_mut(dst.pbData, dst.cbData as usize);
        let copy = Zeroizing::new(bytes.to_vec());
        bytes.zeroize();
        LocalFree(dst.pbData.cast());
        copy
    };
    ensure!(!output.is_empty(), "Windows DPAPI returned empty data");
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn go_token_fields_roundtrip() {
        let data = serde_json::json!({
            "access_token":"fake-access", "refresh_token":"fake-refresh",
            "expires_in":14400, "savedAt":1710000000
        });
        let token: Token = serde_json::from_value(data.clone()).unwrap();
        assert_eq!(serde_json::to_value(&token).unwrap(), data);
    }

    #[test]
    fn corrupt_credentials_are_preserved() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("tokens.dpapi");
        std::fs::write(&path, b"damaged").unwrap();
        assert!(Token::load(&path).is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"damaged");
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_roundtrip() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("tokens.dpapi");
        let token = Token {
            access_token: "fake-access".into(),
            refresh_token: "fake-refresh".into(),
            expires_in: 14400,
            saved_at: 1710000000,
        };
        token.save(&path).unwrap();
        let encrypted = std::fs::read(&path).unwrap();
        assert!(!String::from_utf8_lossy(&encrypted).contains("fake-access"));
        let loaded = Token::load(&path).unwrap().unwrap();
        assert_eq!(loaded.access_token, token.access_token);
        assert_eq!(loaded.refresh_token, token.refresh_token);
    }
}
