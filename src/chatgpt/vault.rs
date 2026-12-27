use super::{crypto, fail};
use crate::error::Result;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Read, Write},
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION, LocalFree},
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};

const LIMIT: usize = 4 * 1024 * 1024;

#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Identity {
    pub issuer: String,
    pub subject: String,
    pub email: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Tokens {
    pub access: String,
    pub refresh: Option<String>,
    pub id: String,
    pub scopes: String,
    pub expires_at: u64,
    pub earliest_refresh_at: Option<u64>,
}

impl Tokens {
    pub fn permits_plan(&self) -> bool {
        ["chatgpt.tokens.use.direct", "resource.invoke"]
            .iter()
            .all(|required| {
                self.scopes
                    .split_ascii_whitespace()
                    .any(|grant| grant == *required)
            })
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct Profile {
    pub number: u32,
    pub client_id: String,
    pub identity: Identity,
    pub tokens: Option<Tokens>,
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct State {
    pub host_id: String,
    pub active: Option<u32>,
    pub pending_client: Option<String>,
    pub profiles: Vec<Profile>,
}

impl State {
    pub fn active(&self) -> Option<&Profile> {
        self.profiles
            .iter()
            .find(|profile| Some(profile.number) == self.active)
    }

    pub fn profile_mut(&mut self, number: u32) -> Result<&mut Profile> {
        self.profiles
            .iter_mut()
            .find(|profile| profile.number == number)
            .ok_or_else(|| fail("Unknown ChatGPT profile. Use 'jarvis chatgpt profiles'."))
    }
}

pub(crate) struct Vault {
    root: PathBuf,
}

impl Vault {
    #[cfg(test)]
    pub(crate) fn at(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn open() -> Result<Self> {
        Self::open_for("chatgpt")
    }

    pub(crate) fn open_google() -> Result<Self> {
        Self::open_for("google")
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn open_gemini() -> Result<Self> {
        Self::open_for("gemini")
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn open_exa() -> Result<Self> {
        Self::open_for("exa")
    }

    fn open_for(provider: &str) -> Result<Self> {
        let root = dirs::data_local_dir()
            .ok_or_else(|| fail("Cannot locate Windows local app data."))?
            .join("Jarvis")
            .join(provider);
        Ok(Self { root })
    }

    pub(super) fn load(&self) -> Result<State> {
        self.load_value()
    }

    pub(crate) fn load_value<T: Default + serde::de::DeserializeOwned>(&self) -> Result<T> {
        let path = self.root.join("credentials.dpapi");
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
            Err(_) => return Err(fail("Cannot read the protected credential store.")),
        };
        let mut bytes = Vec::new();
        file.take(LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| fail("Cannot read the protected credential store."))?;
        if bytes.len() > LIMIT {
            return Err(fail("The protected credential store exceeds its limit."));
        }
        let mut plaintext = protect_local(&mut bytes, false, None)?;
        let result = serde_json::from_slice(&plaintext)
            .map_err(|_| fail("The protected credential store is invalid."));
        plaintext.fill(0);
        result
    }

    pub fn lock(&self) -> Result<VaultLock<'_>> {
        self.try_exclusive()?.ok_or_else(|| fail(
            "Another J.A.R.V.I.S. process is accessing this credential store. Try again when it finishes.",
        ))
    }

    pub(super) async fn lock_for_refresh(&self) -> Result<VaultLock<'_>> {
        for _ in 0..6 {
            if let Some(lock) = self.try_exclusive()? {
                return Ok(lock);
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        self.lock()
    }

    fn try_exclusive(&self) -> Result<Option<VaultLock<'_>>> {
        fs::create_dir_all(&self.root)
            .map_err(|_| fail("Cannot create the protected credential directory."))?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.root.join("session.lock"))
            .map_err(|_| fail("Cannot open the credential store lock."))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(VaultLock {
                vault: self,
                _file: file,
            })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(_)) => Err(fail("Cannot lock the protected credential store.")),
        }
    }
}

pub(crate) struct VaultLock<'a> {
    vault: &'a Vault,
    _file: File,
}

impl VaultLock<'_> {
    pub(super) fn load(&self) -> Result<State> {
        self.vault.load()
    }

    pub(super) fn ensure_host(&self, state: &mut State) -> Result<()> {
        if state.host_id.is_empty() {
            state.host_id = crypto::host_id()?;
            self.save(state)?;
        }
        Ok(())
    }

    pub(super) fn save(&self, state: &State) -> Result<()> {
        self.save_value(state)
    }

    pub(crate) fn load_value<T: Default + serde::de::DeserializeOwned>(&self) -> Result<T> {
        self.vault.load_value()
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn clear_value(&self) -> Result<()> {
        match fs::remove_file(self.vault.root.join("credentials.dpapi")) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(fail("Cannot remove the protected credential file.")),
        }
    }

    pub(crate) fn save_value<T: Serialize>(&self, state: &T) -> Result<()> {
        let mut bytes = serde_json::to_vec(state)
            .map_err(|_| fail("Cannot encode the protected credential store."))?;
        let encrypted = protect_local(&mut bytes, true, None);
        bytes.fill(0);
        let encrypted = encrypted?;
        if encrypted.len() > LIMIT {
            return Err(fail("The protected credential store exceeds its limit."));
        }
        let mut file = tempfile::NamedTempFile::new_in(&self.vault.root)
            .map_err(|_| fail("Cannot open a temporary protected credential file."))?;
        file.write_all(&encrypted)
            .and_then(|()| file.as_file().sync_all())
            .map_err(|_| fail("Cannot write the protected credential file."))?;
        let path = self.vault.root.join("credentials.dpapi");
        let mut retry_delays = [5, 10, 20].into_iter();
        loop {
            match file.persist(&path) {
                Ok(_) => return Ok(()),
                Err(error) => {
                    let code = error.error.raw_os_error().map(|code| code as u32);
                    // Retry only the atomic replacement of the same synced file under the vault lock.
                    if matches!(
                        code,
                        Some(ERROR_ACCESS_DENIED | ERROR_LOCK_VIOLATION | ERROR_SHARING_VIOLATION)
                    ) && let Some(delay) = retry_delays.next()
                    {
                        file = error.file;
                        std::thread::sleep(std::time::Duration::from_millis(delay));
                        continue;
                    }
                    return Err(fail(match code {
                        Some(code) => format!(
                            "Cannot replace the protected credential file (Windows error {code})."
                        ),
                        None => "Cannot replace the protected credential file.".into(),
                    }));
                }
            }
        }
    }
}

pub(crate) fn protect_local(
    input: &mut [u8],
    protect: bool,
    purpose: Option<&[u8]>,
) -> Result<Vec<u8>> {
    let entropy = purpose.map(|value| CRYPT_INTEGER_BLOB {
        cbData: value.len() as u32,
        pbData: value.as_ptr().cast_mut(),
    });
    let entropy = entropy.as_ref().map_or(null(), std::ptr::from_ref);
    let input = CRYPT_INTEGER_BLOB {
        cbData: input.len() as u32,
        pbData: input.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &input,
                windows_sys::core::w!("J.A.R.V.I.S."),
                entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if ok == 0 || output.pbData.is_null() {
        return Err(fail(
            "Windows DPAPI could not open or protect this data for the current user.",
        ));
    }
    let native = unsafe { std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize) };
    let data = native.to_vec();
    native.fill(0);
    unsafe { LocalFree(output.pbData.cast()) };
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn refresh_lock_waits_for_exclusive_holder_to_release() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::at(dir.path().into());
        let held = vault.lock().unwrap();
        let waiting = vault.lock_for_refresh();
        tokio::pin!(waiting);
        tokio::select! {
            biased;
            _ = &mut waiting => panic!("refresh passed an exclusive holder"),
            _ = tokio::task::yield_now() => {}
        }
        drop(held);
        let acquired = waiting.await.unwrap();
        assert!(vault.try_exclusive().unwrap().is_none());
        drop(acquired);
        assert!(vault.try_exclusive().unwrap().is_some());
    }
    #[test]
    fn dpapi_vault_keeps_registration_stable_and_rotates_credentials_under_lock() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault {
            root: dir.path().into(),
        };
        let locked = vault.lock().unwrap();
        assert!(vault.lock().is_err());
        let mut state = locked.load().unwrap();
        locked.ensure_host(&mut state).unwrap();
        let host = state.host_id.clone();
        state.active = Some(1);
        state.profiles.push(Profile {
            number: 1,
            client_id: "fixture-client".into(),
            identity: Identity {
                issuer: "https://auth.openai.com".into(),
                subject: "fixture-user".into(),
                email: None,
            },
            tokens: Some(Tokens {
                access: "test-access-never-plaintext".into(),
                refresh: Some("fixture-refresh".into()),
                id: "fixture-id".into(),
                scopes: "openid".into(),
                expires_at: 100,
                earliest_refresh_at: None,
            }),
        });
        locked.save(&state).unwrap();
        let encrypted = fs::read(dir.path().join("credentials.dpapi")).unwrap();
        assert!(
            !encrypted
                .windows(b"test-access-never-plaintext".len())
                .any(|p| p == b"test-access-never-plaintext")
        );
        drop(locked);
        let reopened = Vault {
            root: dir.path().into(),
        };
        let locked = reopened.lock().unwrap();
        let mut state = locked.load().unwrap();
        locked.ensure_host(&mut state).unwrap();
        assert_eq!(state.host_id, host);
        assert_eq!(state.active().unwrap().client_id, "fixture-client");
        let profile = state.profile_mut(1).unwrap();
        assert_eq!(
            profile.tokens.as_ref().unwrap().refresh.as_deref(),
            Some("fixture-refresh")
        );
        profile.tokens.as_mut().unwrap().refresh = Some("rotated-refresh".into());
        locked.save(&state).unwrap();
        assert_eq!(
            locked
                .load()
                .unwrap()
                .active()
                .unwrap()
                .tokens
                .as_ref()
                .unwrap()
                .refresh
                .as_deref(),
            Some("rotated-refresh")
        );
        state.profile_mut(1).unwrap().tokens = None;
        locked.save(&state).unwrap();
        assert!(locked.load().unwrap().active().unwrap().tokens.is_none());
    }
}
