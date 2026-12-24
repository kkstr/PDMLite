//! File contents, kept as plain files named by checksum. One is only removed
//! long after the version that held it was replaced, and if nothing else needs it.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use tempfile::NamedTempFile;

use crate::checksum::{self, Checksum};
use crate::error::{Error, IoContext, Result};

pub(crate) struct Store {
    objects: PathBuf,
    incoming: PathBuf,
}

impl Store {
    pub fn at(root: &Path) -> Self {
        Self {
            objects: root.join("objects"),
            incoming: root.join("incoming"),
        }
    }

    pub fn create(root: &Path) -> Result<Self> {
        let store = Self::at(root);
        fs::create_dir(&store.objects).at(&store.objects)?;
        fs::create_dir(&store.incoming).at(&store.incoming)?;
        sync_dir(root)?;
        Ok(store)
    }

    fn path(&self, checksum: &Checksum) -> PathBuf {
        let name = checksum.to_string();
        self.objects.join(&name[..2]).join(name)
    }

    /// Stores content and returns only once it is safely on disk under its checksum.
    /// Being interrupted at any point leaves at worst an unused file.
    pub fn insert(
        &self,
        content: impl Read,
        expected: Option<&Checksum>,
    ) -> Result<(Checksum, u64)> {
        let mut temp = NamedTempFile::new_in(&self.incoming).at(&self.incoming)?;
        let (checksum, length) =
            checksum::copy(content, &mut temp).map_err(|source| Error::Io {
                context: "copying the file into the vault".into(),
                source,
            })?;
        if let Some(&expected) = expected
            && expected != checksum
        {
            return Err(Error::ChecksumMismatch {
                expected,
                actual: checksum,
            });
        }
        temp.as_file().sync_all().at(temp.path())?;
        if let Some(problem) = examine(temp.path(), &checksum)? {
            return Err(Error::Damaged {
                path: temp.path().to_owned(),
                problem,
            });
        }

        let path = self.path(&checksum);
        // Makes it new again, so that it isn't removed as old before it is put to use.
        let _ = File::options()
            .write(true)
            .open(&path)
            .and_then(|file| file.set_modified(SystemTime::now()));
        // Identical content is stored once. If the copy already there is damaged, this replaces it.
        if examine(&path, &checksum)?.is_some() {
            let folder = path.parent().expect("objects are always in a subfolder");
            fs::create_dir_all(folder).at(folder)?;
            temp.persist(&path).map_err(|e| e.error).at(&path)?;
            sync_dir(folder)?;
        }
        // Also done for content that was already there: an earlier, interrupted insert may have
        // created the subfolder without getting this far.
        sync_dir(&self.objects)?;
        Ok((checksum, length))
    }

    /// Writes a megabyte where uploads arrive, makes sure it is on disk, and removes it. Fails on
    /// a full or read-only disk.
    pub fn probe(&self) -> Result<()> {
        let mut temp = NamedTempFile::new_in(&self.incoming).at(&self.incoming)?;
        temp.write_all(&vec![0; 1 << 20]).at(temp.path())?;
        temp.as_file().sync_all().at(temp.path())?;
        temp.close().at(&self.incoming)
    }

    /// Removes what uploads cut short by a power cut or a kill left behind. Only old files, because
    /// a newer one may belong to a command that is still running. Returns how many were removed.
    pub fn clean_incoming(&self, older_than: Duration) -> Result<usize> {
        let (mut removed, mut failed) = (0, None);
        for entry in fs::read_dir(&self.incoming).at(&self.incoming)? {
            let path = entry.at(&self.incoming)?.path();
            match remove_if_old(&path, older_than) {
                Ok(true) => removed += 1,
                Ok(false) => {}
                // One file that can't be removed mustn't keep the others.
                Err(e) => failed = Some(Err(e).at(&path)),
            }
        }
        failed.unwrap_or(Ok(removed))
    }

    /// Refuses if content stored a moment ago was removed since. Asked inside the transaction that
    /// puts it to use, because removing also happens inside one.
    pub fn require(&self, (checksum, _): &(Checksum, u64)) -> Result<()> {
        self.open(checksum).map(|_| ())
    }

    /// Removes stored content that has lain there for longer than this. `false` means that it was
    /// too new, or gone already.
    pub fn remove(&self, checksum: &Checksum, older_than: Duration) -> Result<bool> {
        let path = self.path(checksum);
        match remove_if_old(&path, older_than) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            other => other.at(&path),
        }
    }

    pub fn open(&self, checksum: &Checksum) -> Result<File> {
        let path = self.path(checksum);
        match File::open(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Err(Error::Damaged {
                path,
                problem: "missing",
            }),
            other => other.at(&path),
        }
    }

    /// Copies stored content out. On an error, whatever reached `to` must be thrown away.
    pub fn read(&self, checksum: &Checksum, to: impl Write) -> Result<()> {
        let path = self.path(checksum);
        let (actual, _) = checksum::copy(self.open(checksum)?, to).at(&path)?;
        if actual != *checksum {
            return Err(Error::Damaged {
                path,
                problem: "damaged",
            });
        }
        Ok(())
    }

    /// Re-reads a stored file in full. Returns what is wrong with it, if anything.
    pub fn check(&self, checksum: &Checksum) -> Result<Option<Error>> {
        let path = self.path(checksum);
        Ok(examine(&path, checksum)?.map(|problem| Error::Damaged { path, problem }))
    }
}

/// Only plain files. Folders and links were not made by us, so they are left alone.
fn remove_if_old(path: &Path, older_than: Duration) -> io::Result<bool> {
    let found = fs::symlink_metadata(path)?;
    // A time in the future, after the clock has been set back, doesn't count as old.
    let age = SystemTime::now().duration_since(found.modified()?);
    if !found.is_file() || !age.is_ok_and(|age| age > older_than) {
        return Ok(false);
    }
    fs::remove_file(path)?;
    Ok(true)
}

fn examine(path: &Path, expected: &Checksum) -> Result<Option<&'static str>> {
    let file = match File::open(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Some("missing")),
        other => other.at(path)?,
    };
    let (actual, _) = Checksum::of(file).at(path)?;
    Ok((actual != *expected).then_some("damaged"))
}

/// Makes a new or renamed entry in a folder survive a power cut. Windows has no equivalent.
pub(crate) fn sync_dir(path: &Path) -> Result<()> {
    if cfg!(unix) {
        File::open(path).and_then(|dir| dir.sync_all()).at(path)?;
    }
    Ok(())
}
