//! Keeps the key where only this Windows user can use it.

#[cfg(windows)]
pub use windows::*;

#[cfg(windows)]
mod windows {
    use std::time::{SystemTime, UNIX_EPOCH};

    use anyhow::{Context, Result};
    use windows_dpapi::{Scope, decrypt_data, encrypt_data};
    use windows_registry::CURRENT_USER;

    /// Mixed in, so that another program's request to unseal doesn't open it by accident. Anything
    /// running as this user can still find it: that is as far as this protects.
    const PURPOSE: &[u8] = b"PDMLite vault key";

    pub fn seal(text: &str) -> Result<String> {
        let sealed = encrypt_data(text.as_bytes(), Scope::User, Some(PURPOSE))
            .context("Windows could not protect the key")?;
        Ok(sealed.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    pub fn unseal(sealed: &str) -> Result<String> {
        let bytes = (0..sealed.len())
            .step_by(2)
            .map(|at| {
                let pair = sealed.get(at..at + 2).context("cut short")?;
                Ok(u8::from_str_radix(pair, 16)?)
            })
            .collect::<Result<Vec<u8>>>()?;
        let plain = decrypt_data(&bytes, Scope::User, Some(PURPOSE))
            .context("Windows could not read the key")?;
        Ok(String::from_utf8(plain)?)
    }

    /// A name for this Windows session. It is kept in a key that Windows throws away when the user
    /// signs out or the computer is restarted.
    pub fn session() -> Result<String> {
        let key = CURRENT_USER
            .options()
            .read()
            .write()
            .create()
            .volatile()
            .open(r"Software\PDMLite-Session")?;
        if let Ok(name) = key.get_string("Name") {
            return Ok(name);
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
        key.set_string("Name", format!("{}-{}", now.as_nanos(), std::process::id()))?;
        // Read back, because another program may have named it at the same moment.
        Ok(key.get_string("Name")?)
    }
}

/// The helper is a Windows program. Elsewhere it is only built for the tests.
#[cfg(not(windows))]
mod other {
    use anyhow::{Result, bail};

    pub fn seal(_: &str) -> Result<String> {
        bail!("only Windows can protect a key")
    }

    pub fn unseal(_: &str) -> Result<String> {
        bail!("only Windows can protect a key")
    }

    pub fn session() -> Result<String> {
        Ok("this one".into())
    }
}

#[cfg(not(windows))]
pub use other::*;
