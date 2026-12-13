//! Current-user DPAPI credentials on Windows, Keychain-backed AEAD on macOS.

use crate::error;
use anyhow::Result;
use reqwest::Url;
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::Path,
};
use tempfile::NamedTempFile;
use zeroize::Zeroizing;

const CONFIG_ERROR: &str = "接続情報を処理できません。Immich に再接続してください。";

pub(crate) fn credentials<'a>(url: &str, key: &'a str) -> Result<(String, &'a str)> {
    let url = url.trim().trim_end_matches('/');
    let invalid_url = || {
        error(
            400,
            "Immich サーバーの URL を http:// または https:// から入力してください。",
        )
    };
    if url.len() > 2048
        || url
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '\\' | '?' | '#'))
        || !url.split_once("://").is_some_and(|(_, after)| {
            !after.starts_with('/') && !after.split('/').next().unwrap_or_default().contains('@')
        })
    {
        return Err(invalid_url());
    }
    let parsed = Url::parse(url).map_err(|_| invalid_url())?;
    if !matches!(parsed.scheme(), "https" | "http")
        || !parsed.has_host()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port() == Some(0)
    {
        return Err(invalid_url());
    }
    let key = key.trim();
    if !(1..=4096).contains(&key.len()) || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(error(400, "有効な Immich API キーを入力してください。"));
    }
    let mut base = parsed.as_str().trim_end_matches('/').to_string();
    if !base.ends_with("/api") {
        base.push_str("/api");
    }
    Ok((base, key))
}

#[cfg(windows)]
fn protect(data: &[u8], decrypt: bool) -> Result<Zeroizing<Vec<u8>>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    use zeroize::Zeroize;
    let input = CRYPT_INTEGER_BLOB {
        cbData: data
            .len()
            .try_into()
            .map_err(|_| error(500, CONFIG_ERROR))?,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: Both APIs read the input blob synchronously, never mutate its
    // backing slice, and allocate an output buffer for the caller on success.
    let ok = unsafe {
        if decrypt {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if ok == 0 || output.pbData.is_null() {
        return Err(error(500, CONFIG_ERROR));
    }
    // SAFETY: Windows returned cbData initialized bytes owned by this call.
    // Wipe that memory and release it once using the matching Win32 allocator.
    unsafe {
        let result = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let copy = Zeroizing::new(result.to_vec());
        result.zeroize();
        LocalFree(output.pbData.cast());
        Ok(copy)
    }
}

#[cfg(target_os = "macos")]
mod keychain {
    use super::*;
    use ring::{
        aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM},
        rand::{SecureRandom, SystemRandom},
    };
    use std::{ffi::c_void, ptr};

    const SERVICE: &[u8] = b"jp.lumenstudio.desktop";
    const ACCOUNT: &[u8] = b"local-settings-v1";
    const MAGIC: &[u8] = b"LumenMac01";
    const NOT_FOUND: i32 = -25300;
    const DUPLICATE: i32 = -25299;

    // The file-based default login Keychain works with unsigned development builds
    // too. Neither keys nor passwords are passed to subprocesses or written to disk.
    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        fn SecKeychainFindGenericPassword(
            keychain: *const c_void,
            service_len: u32,
            service: *const u8,
            account_len: u32,
            account: *const u8,
            len: *mut u32,
            data: *mut *mut c_void,
            item: *mut *mut c_void,
        ) -> i32;
        fn SecKeychainAddGenericPassword(
            keychain: *const c_void,
            service_len: u32,
            service: *const u8,
            account_len: u32,
            account: *const u8,
            len: u32,
            data: *const c_void,
            item: *mut *mut c_void,
        ) -> i32;
        fn SecKeychainItemFreeContent(attrs: *mut c_void, data: *mut c_void) -> i32;
    }
    fn locked() -> anyhow::Error {
        error(500, "Lumen の暗号鍵を取得できません。ログインキーチェーンのロックとアクセス許可を確認してください。")
    }
    fn secret(create: bool) -> Result<Zeroizing<[u8; 32]>> {
        let mut key = Zeroizing::new([0u8; 32]);
        let mut length = 0;
        let mut data = ptr::null_mut();
        // SAFETY: Service/account are immutable byte slices with explicit lengths.
        // Security allocates the returned bytes and owns them until FreeContent.
        let status = unsafe {
            SecKeychainFindGenericPassword(
                ptr::null(),
                SERVICE.len() as u32,
                SERVICE.as_ptr(),
                ACCOUNT.len() as u32,
                ACCOUNT.as_ptr(),
                &mut length,
                &mut data,
                ptr::null_mut(),
            )
        };
        if status == 0 && !data.is_null() {
            let valid = length as usize == key.len();
            // SAFETY: Copy exactly the reported bytes only for a valid key, then
            // release the result even if the Keychain item has the wrong length.
            unsafe {
                if valid {
                    ptr::copy_nonoverlapping(data.cast::<u8>(), key.as_mut_ptr(), key.len());
                }
                SecKeychainItemFreeContent(ptr::null_mut(), data);
            }
            return if valid { Ok(key) } else { Err(locked()) };
        }
        if status != NOT_FOUND || !create {
            return Err(locked());
        }
        SystemRandom::new().fill(&mut *key).map_err(|_| locked())?;
        // SAFETY: All buffers are borrowed for the duration of the synchronous call.
        let status = unsafe {
            SecKeychainAddGenericPassword(
                ptr::null(),
                SERVICE.len() as u32,
                SERVICE.as_ptr(),
                ACCOUNT.len() as u32,
                ACCOUNT.as_ptr(),
                key.len() as u32,
                key.as_ptr().cast(),
                ptr::null_mut(),
            )
        };
        match status {
            0 => Ok(key),
            DUPLICATE => secret(false), // Another instance won the creation race.
            _ => Err(locked()),
        }
    }
    pub(super) fn protect(data: &[u8], decrypt: bool) -> Result<Zeroizing<Vec<u8>>> {
        let bad = || error(500, CONFIG_ERROR);
        let material = secret(!decrypt)?;
        let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &*material).map_err(|_| bad())?);
        crypt(&key, data, decrypt)
    }
    fn crypt(key: &LessSafeKey, data: &[u8], decrypt: bool) -> Result<Zeroizing<Vec<u8>>> {
        let bad = || error(500, CONFIG_ERROR);
        let mut nonce = [0u8; 12];
        if decrypt {
            let bytes = data.strip_prefix(MAGIC).ok_or_else(bad)?;
            let (iv, body) = bytes.split_at_checked(12).ok_or_else(bad)?;
            nonce.copy_from_slice(iv);
            let mut plain = Zeroizing::new(body.to_vec());
            let len = key
                .open_in_place(
                    Nonce::assume_unique_for_key(nonce),
                    Aad::from(MAGIC),
                    &mut plain,
                )
                .map_err(|_| bad())?
                .len();
            plain.truncate(len);
            Ok(plain)
        } else {
            SystemRandom::new().fill(&mut nonce).map_err(|_| bad())?;
            let mut body = Zeroizing::new(data.to_vec());
            let tag = key
                .seal_in_place_separate_tag(
                    Nonce::assume_unique_for_key(nonce),
                    Aad::from(MAGIC),
                    &mut body,
                )
                .map_err(|_| bad())?;
            Ok(Zeroizing::new(
                [MAGIC, &nonce, &body, tag.as_ref()].concat(),
            ))
        }
    }
    #[test]
    fn settings_are_authenticated_and_randomized() {
        let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &[7; 32]).unwrap());
        let bytes = b"test settings";
        let mut a = crypt(&key, bytes, false).unwrap();
        assert_ne!(a, crypt(&key, bytes, false).unwrap());
        assert_eq!(&crypt(&key, &a, true).unwrap()[..], bytes);
        a[MAGIC.len() + 12] ^= 1;
        assert!(crypt(&key, &a, true).is_err());
        assert!(crypt(&key, bytes, true).is_err());
    }
}
#[cfg(target_os = "macos")]
use keychain::protect;

#[cfg(target_os = "android")]
mod android_key {
    //! The Android app keeps a random AES-256 key wrapped by Android Keystore and
    //! passes it to this process at start. Settings never leave the app's storage.
    use super::*;
    use base64::Engine;
    use ring::{
        aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM},
        rand::{SecureRandom, SystemRandom},
    };
    const MAGIC: &[u8] = b"LumenDroid1";

    fn key() -> Result<LessSafeKey> {
        let bad = || error(500, "この端末の暗号化キーを読み込めません。アプリを起動し直してください。");
        let raw = Zeroizing::new(
            base64::engine::general_purpose::STANDARD
                .decode(std::env::var("LUMEN_STORAGE_KEY").map_err(|_| bad())?)
                .map_err(|_| bad())?,
        );
        let unbound = UnboundKey::new(&AES_256_GCM, &raw).map_err(|_| bad())?;
        Ok(LessSafeKey::new(unbound))
    }
    pub(super) fn protect(data: &[u8], decrypt: bool) -> Result<Zeroizing<Vec<u8>>> {
        let key = key()?;
        let bad = || error(500, CONFIG_ERROR);
        let mut nonce = [0u8; 12];
        if decrypt {
            let bytes = data.strip_prefix(MAGIC).ok_or_else(bad)?;
            let (iv, body) = bytes.split_at_checked(12).ok_or_else(bad)?;
            nonce.copy_from_slice(iv);
            let mut plain = Zeroizing::new(body.to_vec());
            let len = key
                .open_in_place(Nonce::assume_unique_for_key(nonce), Aad::from(MAGIC), &mut plain)
                .map_err(|_| bad())?
                .len();
            plain.truncate(len);
            Ok(plain)
        } else {
            SystemRandom::new().fill(&mut nonce).map_err(|_| bad())?;
            let mut body = Zeroizing::new(data.to_vec());
            let tag = key
                .seal_in_place_separate_tag(Nonce::assume_unique_for_key(nonce), Aad::from(MAGIC), &mut body)
                .map_err(|_| bad())?;
            Ok(Zeroizing::new([MAGIC, &nonce, &body, tag.as_ref()].concat()))
        }
    }
}
#[cfg(target_os = "android")]
use android_key::protect;

#[cfg(not(any(windows, target_os = "macos", target_os = "android")))]
fn protect(_: &[u8], _: bool) -> Result<Zeroizing<Vec<u8>>> {
    Err(error(
        500,
        "この環境では接続情報を暗号化して保存できません。",
    ))
}

/// Protect binary application settings for the current user.
pub fn encrypt_local(data: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    protect(data, false)
}

/// Read an encrypted application setting protected for this user.
pub fn decrypt_local(data: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    protect(data, true)
}

pub(crate) fn temp_file(path: &Path) -> std::io::Result<NamedTempFile> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir)?;
    tempfile::Builder::new().suffix(".part").tempfile_in(dir)
}

/// Protect the URL and API key together to prevent substituting a different destination.
pub fn save_config(path: &Path, url: &str, key: &str) -> Result<()> {
    let pair = credentials(url, key)?;
    let bytes = Zeroizing::new(serde_json::to_vec(&pair).map_err(|_| error(500, CONFIG_ERROR))?);
    let encrypted = encrypt_local(&bytes)?;
    let mut tmp = temp_file(path).map_err(|_| error(500, CONFIG_ERROR))?;
    tmp.write_all(&encrypted)
        .map_err(|_| error(500, CONFIG_ERROR))?;
    tmp.persist(path).map_err(|_| error(500, CONFIG_ERROR))?;
    Ok(())
}

pub fn load_config(path: &Path) -> Result<Option<(String, String)>> {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(error(500, CONFIG_ERROR)),
    };
    let mut data = Vec::new();
    file.take(65537)
        .read_to_end(&mut data)
        .map_err(|_| error(500, CONFIG_ERROR))?;
    if data.is_empty() || data.len() > 65536 {
        return Err(error(500, CONFIG_ERROR));
    }
    let plaintext = decrypt_local(&data)?;
    let (url, key): (String, String) =
        serde_json::from_slice(&plaintext).map_err(|_| error(500, CONFIG_ERROR))?;
    let key = Zeroizing::new(key);
    let (url, key) = credentials(&url, &key)?;
    Ok(Some((url, key.to_owned())))
}

pub fn clear_config(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(_) => Err(error(500, "Immich の接続情報を削除できません。")),
    }
}
