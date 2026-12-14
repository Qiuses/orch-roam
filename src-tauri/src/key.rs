use crate::R;
const SERVICE: &str = "io.qiuses.orchroam.next.github";
const ERROR: &str = "无法访问系统凭据，请解锁钥匙串或重新授权。";
#[cfg(target_os = "macos")]
pub mod os {
    use super::*;
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };
    pub fn put(id: u64, t: &str) -> R<()> {
        set_generic_password(SERVICE, &id.to_string(), t.as_bytes()).map_err(|_| ERROR.into())
    }
    pub fn get(id: u64) -> R<String> {
        String::from_utf8(get_generic_password(SERVICE, &id.to_string()).map_err(|_| ERROR)?)
            .map_err(|_| ERROR.into())
    }
    pub fn remove(id: u64) -> R<()> {
        match delete_generic_password(SERVICE, &id.to_string()) {
            Ok(()) => Ok(()),
            Err(e) if e.code() == -25300 => Ok(()),
            _ => Err(ERROR.into()),
        }
    }
}
#[cfg(windows)]
pub mod os {
    use super::*;
    use windows_sys::Win32::{Foundation::GetLastError, Security::Credentials::*};
    fn name(id: u64) -> Vec<u16> {
        format!("{SERVICE}/{id}\0").encode_utf16().collect()
    }
    pub fn put(id: u64, t: &str) -> R<()> {
        let mut target = name(id);
        let mut user: Vec<u16> = format!("{id}\0").encode_utf16().collect();
        let mut token = t.as_bytes().to_vec();
        let mut c: CREDENTIALW = unsafe { std::mem::zeroed() };
        c.Type = CRED_TYPE_GENERIC;
        c.TargetName = target.as_mut_ptr();
        c.UserName = user.as_mut_ptr();
        c.CredentialBlob = token.as_mut_ptr();
        c.CredentialBlobSize = token.len() as u32;
        c.Persist = CRED_PERSIST_LOCAL_MACHINE;
        if unsafe { CredWriteW(&c, 0) } == 0 {
            Err(ERROR.into())
        } else {
            Ok(())
        }
    }
    pub fn get(id: u64) -> R<String> {
        let mut p = std::ptr::null_mut();
        unsafe {
            if CredReadW(name(id).as_ptr(), CRED_TYPE_GENERIC, 0, &mut p) == 0 {
                return Err(ERROR.into());
            }
            let v = if (*p).CredentialBlobSize > 0 {
                std::slice::from_raw_parts((*p).CredentialBlob, (*p).CredentialBlobSize as usize)
                    .to_vec()
            } else {
                vec![]
            };
            CredFree(p.cast());
            String::from_utf8(v).map_err(|_| ERROR.into())
        }
    }
    pub fn remove(id: u64) -> R<()> {
        unsafe {
            if CredDeleteW(name(id).as_ptr(), CRED_TYPE_GENERIC, 0) != 0 || GetLastError() == 1168 {
                Ok(())
            } else {
                Err(ERROR.into())
            }
        }
    }
}
