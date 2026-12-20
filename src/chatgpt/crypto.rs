use super::fail;
use crate::error::Result;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Security::Cryptography::*;

pub(crate) fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    let status = unsafe {
        BCryptGenRandom(
            null_mut(),
            bytes.as_mut_ptr(),
            N as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status < 0 {
        return Err(fail("Windows could not generate secure random data."));
    }
    Ok(bytes)
}

pub(super) fn host_id() -> Result<String> {
    let mut b = random::<16>()?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|v| format!("{v:02x}")).collect();
    Ok(format!(
        "urn:uuid:{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
}

struct Algorithm(BCRYPT_ALG_HANDLE);

impl Algorithm {
    fn open(name: *const u16) -> Result<Self> {
        let mut handle = null_mut();
        if unsafe { BCryptOpenAlgorithmProvider(&mut handle, name, null(), 0) } < 0 {
            return Err(fail(
                "Windows could not initialize the cryptographic provider.",
            ));
        }
        Ok(Self(handle))
    }
}

impl Drop for Algorithm {
    fn drop(&mut self) {
        unsafe { BCryptCloseAlgorithmProvider(self.0, 0) };
    }
}

pub(crate) fn sha256(data: &[u8]) -> Result<[u8; 32]> {
    let algorithm = Algorithm::open(BCRYPT_SHA256_ALGORITHM)?;
    let mut digest = [0; 32];
    if unsafe {
        BCryptHash(
            algorithm.0,
            null(),
            0,
            data.as_ptr(),
            data.len() as u32,
            digest.as_mut_ptr(),
            32,
        )
    } < 0
    {
        return Err(fail("Windows could not calculate a SHA-256 digest."));
    }
    Ok(digest)
}

pub(crate) fn sha256_reader(mut reader: impl std::io::Read) -> Result<[u8; 32]> {
    struct Hash(BCRYPT_HASH_HANDLE);
    impl Drop for Hash {
        fn drop(&mut self) {
            unsafe { BCryptDestroyHash(self.0) };
        }
    }
    let invalid = || fail("Windows could not fingerprint the import source.");
    let algorithm = Algorithm::open(BCRYPT_SHA256_ALGORITHM)?;
    let mut handle = null_mut();
    if unsafe { BCryptCreateHash(algorithm.0, &mut handle, null_mut(), 0, null(), 0, 0) } < 0 {
        return Err(invalid());
    }
    let hash = Hash(handle);
    let mut buffer = [0; 32 * 1024];
    loop {
        let len = reader.read(&mut buffer)?;
        if len == 0 {
            break;
        }
        if unsafe { BCryptHashData(hash.0, buffer.as_ptr(), len as u32, 0) } < 0 {
            return Err(invalid());
        }
    }
    let mut digest = [0; 32];
    if unsafe { BCryptFinishHash(hash.0, digest.as_mut_ptr(), 32, 0) } < 0 {
        return Err(invalid());
    }
    Ok(digest)
}

struct Key(BCRYPT_KEY_HANDLE);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe { BCryptDestroyKey(self.0) };
    }
}

pub(super) fn verify_rs256(n: &[u8], e: &[u8], data: &[u8], sig: &[u8]) -> Result<()> {
    let invalid = || fail("OpenAI's ID-token signature could not be verified.");
    if !(256..=1024).contains(&n.len()) || !(1..=8).contains(&e.len()) || sig.len() != n.len() {
        return Err(invalid());
    }
    let mut blob = Vec::with_capacity(24 + e.len() + n.len());
    for field in [
        BCRYPT_RSAPUBLIC_MAGIC,
        (n.len() * 8) as u32,
        e.len() as u32,
        n.len() as u32,
        0,
        0,
    ] {
        blob.extend(field.to_le_bytes());
    }
    blob.extend(e);
    blob.extend(n);
    let rsa = Algorithm::open(BCRYPT_RSA_ALGORITHM)?;
    let mut key = null_mut();
    if unsafe {
        BCryptImportKeyPair(
            rsa.0,
            null_mut(),
            BCRYPT_RSAPUBLIC_BLOB,
            &mut key,
            blob.as_ptr(),
            blob.len() as u32,
            0,
        )
    } < 0
    {
        return Err(invalid());
    }
    let key = Key(key);
    let digest = sha256(data)?;
    let padding = BCRYPT_PKCS1_PADDING_INFO {
        pszAlgId: BCRYPT_SHA256_ALGORITHM,
    };
    if unsafe {
        BCryptVerifySignature(
            key.0,
            (&raw const padding).cast(),
            digest.as_ptr(),
            32,
            sig.as_ptr(),
            sig.len() as u32,
            BCRYPT_PAD_PKCS1,
        )
    } < 0
    {
        return Err(invalid());
    }
    Ok(())
}

pub(crate) fn encode(data: &[u8]) -> Result<String> {
    let flags = CRYPT_STRING_BASE64URI | CRYPT_STRING_NOCRLF;
    let mut len = 0;
    let ok = unsafe {
        CryptBinaryToStringA(
            data.as_ptr(),
            data.len() as u32,
            flags,
            null_mut(),
            &mut len,
        )
    };
    if ok == 0 {
        return Err(fail("Windows could not encode Base64URL."));
    }
    let mut out = vec![0; len as usize];
    let ok = unsafe {
        CryptBinaryToStringA(
            data.as_ptr(),
            data.len() as u32,
            flags,
            out.as_mut_ptr(),
            &mut len,
        )
    };
    if ok == 0 {
        return Err(fail("Windows could not encode Base64URL."));
    }
    out.truncate(len as usize);
    let text = String::from_utf8(out).map_err(|_| fail("Invalid Base64URL output."))?;
    Ok(text.trim_end_matches(['\0', '=']).to_owned())
}

pub(crate) fn decode(text: &str) -> Result<Vec<u8>> {
    let invalid = || fail("OpenAI returned invalid Base64URL data.");
    if text.is_empty()
        || text.len() % 4 == 1
        || !text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return Err(invalid());
    }
    let mut out = vec![0; text.len()];
    let mut len = out.len() as u32;
    let ok = unsafe {
        CryptStringToBinaryA(
            text.as_ptr(),
            text.len() as u32,
            CRYPT_STRING_BASE64URI,
            out.as_mut_ptr(),
            &mut len,
            null_mut(),
            null_mut(),
        )
    };
    if ok == 0 {
        return Err(invalid());
    }
    out.truncate(len as usize);
    if encode(&out)? != text {
        return Err(invalid());
    }
    Ok(out)
}
