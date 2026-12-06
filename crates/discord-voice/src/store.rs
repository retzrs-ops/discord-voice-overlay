//! Client ID・Client Secret・トークンを、WindowsのDPAPIで暗号化して利用者のPC内に保存する。
//! 暗号化した中身は、同じWindowsユーザーでしか戻せない。

use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;

use crate::Error;

/// 設定や画像の設定と同じ場所に置く。アンインストール時に消すか選ぶのはこのフォルダ。
pub const APP_DIR_NAME: &str = "DiscordVoiceOverlay";
const FILE_NAME: &str = "credentials.bin";
/// 他のアプリが同じ仕組みで作ったデータと取り違えないための追加の鍵材料（秘密ではない）。
const ENTROPY: &[u8] = b"DiscordVoiceOverlay/credentials/v1";

#[derive(Serialize, Deserialize, Clone, Default, PartialEq)]
pub struct Credentials {
    pub client_id: String,
    pub client_secret: String,
    #[serde(default)]
    pub access_token: Option<String>,
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// アクセストークンの期限（UNIX秒）
    #[serde(default)]
    pub expires_at: u64,
}

impl Credentials {
    pub fn new(client_id: impl Into<String>, client_secret: impl Into<String>) -> Self {
        Self { client_id: client_id.into(), client_secret: client_secret.into(), ..Default::default() }
    }

    pub fn clear_tokens(&mut self) {
        self.access_token = None;
        self.refresh_token = None;
        self.expires_at = 0;
    }
}

// 秘密の値がログに出ないよう、Debug では伏せる。
impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("client_id", &self.client_id)
            .field("client_secret", &"<伏せ字>")
            .field("access_token", &self.access_token.as_ref().map(|_| "<伏せ字>"))
            .field("refresh_token", &self.refresh_token.as_ref().map(|_| "<伏せ字>"))
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[derive(Clone, Debug)]
pub struct CredentialStore {
    path: PathBuf,
}

impl CredentialStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// `%APPDATA%\DiscordVoiceOverlay\credentials.bin`
    pub fn default_location() -> Result<Self, Error> {
        let appdata = std::env::var_os("APPDATA").ok_or_else(|| Error::Store("APPDATA が見つかりません".into()))?;
        Ok(Self::new(PathBuf::from(appdata).join(APP_DIR_NAME).join(FILE_NAME)))
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    pub fn load(&self) -> Result<Option<Credentials>, Error> {
        let data = match std::fs::read(&self.path) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(Error::Store(format!("読み込みに失敗: {e}"))),
        };
        let plain = dpapi::unprotect(&data, ENTROPY)?;
        let creds = serde_json::from_slice(&plain).map_err(|e| Error::Store(format!("中身が壊れています: {e}")))?;
        Ok(Some(creds))
    }

    pub fn save(&self, creds: &Credentials) -> Result<(), Error> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| Error::Store(format!("フォルダを作れません: {e}")))?;
        }
        let plain = serde_json::to_vec(creds).map_err(|e| Error::Store(e.to_string()))?;
        let data = dpapi::protect(&plain, ENTROPY)?;
        // 書きかけで壊れないよう、一時ファイルに書いてから置き換える
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, data).map_err(|e| Error::Store(format!("書き込みに失敗: {e}")))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| Error::Store(format!("置き換えに失敗: {e}")))?;
        Ok(())
    }

    pub fn delete(&self) -> Result<(), Error> {
        match std::fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(Error::Store(format!("削除に失敗: {e}"))),
        }
    }
}

mod dpapi {
    use crate::Error;
    use std::ptr;
    use windows_sys::Win32::Foundation::{GetLastError, LocalFree};
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 }
    }

    unsafe fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData as _);
        v
    }

    pub fn protect(plain: &[u8], entropy: &[u8]) -> Result<Vec<u8>, Error> {
        let input = blob(plain);
        let ent = blob(entropy);
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: ptr::null_mut() };
        unsafe {
            let ok = CryptProtectData(&input, ptr::null(), &ent, ptr::null(), ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out);
            if ok == 0 {
                return Err(Error::Store(format!("暗号化に失敗（Windowsエラー {}）", GetLastError())));
            }
            Ok(take(out))
        }
    }

    pub fn unprotect(data: &[u8], entropy: &[u8]) -> Result<Vec<u8>, Error> {
        let input = blob(data);
        let ent = blob(entropy);
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: ptr::null_mut() };
        unsafe {
            let ok = CryptUnprotectData(&input, ptr::null_mut(), &ent, ptr::null(), ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out);
            if ok == 0 {
                return Err(Error::Store(format!(
                    "復号に失敗（別のWindowsユーザーで保存したか、壊れています。Windowsエラー {}）",
                    GetLastError()
                )));
            }
            Ok(take(out))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_load_roundtrip_and_encrypted_on_disk() {
        let dir = std::env::temp_dir().join(format!("dvo-test-{}", std::process::id()));
        let store = CredentialStore::new(dir.join(FILE_NAME));
        let mut c = Credentials::new("123456", "ひみつのsecret");
        c.access_token = Some("tok".into());
        c.expires_at = 42;
        store.save(&c).unwrap();

        let raw = std::fs::read(store.path()).unwrap();
        assert!(!raw.windows(6).any(|w| w == b"secret"), "平文のまま保存されている");

        assert_eq!(store.load().unwrap(), Some(c));
        store.delete().unwrap();
        assert_eq!(store.load().unwrap(), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn debug_hides_secrets() {
        let mut c = Credentials::new("id", "SECRET_VALUE");
        c.refresh_token = Some("REFRESH_VALUE".into());
        let s = format!("{c:?}");
        assert!(!s.contains("SECRET_VALUE") && !s.contains("REFRESH_VALUE"));
    }
}
