use crate::{Error, Result};

/// Checks that a name works on Windows, where the files are opened, even though the server is Linux.
/// This also keeps path separators out, so a name can never point outside a working folder.
pub fn check(name: &str) -> Result<()> {
    let bad = |reason| {
        Err(Error::InvalidName {
            name: name.to_owned(),
            reason,
        })
    };
    if name.is_empty() {
        return bad("it is empty");
    }
    if name.encode_utf16().count() > 255 {
        return bad("it is longer than 255 characters");
    }
    if name.contains(|c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c)) {
        return bad("it contains a character Windows doesn't allow");
    }
    if name.ends_with(['.', ' ']) {
        return bad("it ends with a dot or a space");
    }
    if is_device(name) {
        return bad("Windows reserves that name");
    }
    Ok(())
}

/// Names such as CON and COM1 are devices on Windows, whatever extension follows.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let stem = stem.to_uppercase();
    if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str()) {
        return true;
    }
    let number = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    matches!(
        number,
        Some("0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
    )
}

/// The form used to compare names, because Windows treats `A.SLDPRT` and `a.sldprt` as one file.
pub(crate) fn key(name: &str) -> String {
    name.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_ordinary_names() {
        for name in [
            "Bracket.SLDPRT",
            "Bærearm 12-3.SLDASM",
            ".hidden",
            "COM10.txt",
            "Console.SLDPRT",
        ] {
            assert!(check(name).is_ok(), "{name}");
        }
    }

    #[test]
    fn rejects_names_windows_cannot_store() {
        let long = "a".repeat(256);
        for name in [
            "",
            ".",
            "..",
            "a/b",
            r"a\b",
            r"..\a",
            "a:b",
            "a*",
            "a\n",
            "a.",
            "a ",
            "con",
            "NUL.SLDPRT",
            "com1.txt",
            "LPT0",
            "conout$.txt",
            &long,
        ] {
            assert!(check(name).is_err(), "{name:?}");
        }
    }
}
