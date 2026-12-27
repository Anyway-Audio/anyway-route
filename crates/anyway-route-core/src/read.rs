// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The one way to open a file for somebody with more rights than whoever may write in its folder
//! (`sudo anyway-route report`): never a link, which could stand for any file of the computer's,
//! nor a pipe or a device, which could keep the reader for good; and no more of it than asked for.

use std::fs::{File, OpenOptions};
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom};
use std::path::Path;

/// Opens an ordinary file for reading; waits for nobody.
pub fn open(path: &Path) -> Result<File> {
    let refused = |why| Err(Error::other(why));
    let mut how = OpenOptions::new();
    how.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        how.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        how.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = match how.open(path) {
        Ok(file) => file,
        #[cfg(unix)]
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => return refused("it is a link"),
        Err(e) => return Err(e),
    };
    // Of what was opened, whatever has the name by now.
    let is = file.metadata()?;
    if is.file_type().is_symlink() {
        return refused("it is a link");
    }
    if !is.is_file() {
        return refused("it is not an ordinary file");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid(2) reads nothing and cannot fail.
        if is.nlink() > 1 && unsafe { libc::geteuid() } == 0 {
            return refused("it is a file of another name too");
        }
    }
    Ok(file)
}

/// A whole file of at most `most` bytes.
pub fn whole(path: &Path, most: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    open(path)?.take(most + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(ErrorKind::FileTooLarge.into());
    }
    Ok(bytes)
}

/// The last `most` bytes of a file, as text.
pub fn tail(path: &Path, most: u64) -> Result<String> {
    let mut file = open(path)?;
    let len = file.seek(SeekFrom::End(0))?;
    file.seek(SeekFrom::Start(len.saturating_sub(most)))?;
    let mut bytes = Vec::new();
    file.take(most).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ordinary_file_is_read_and_no_more_of_it_than_asked() {
        let d = std::env::temp_dir().join(format!("anyway-read-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let file = d.join("a");
        std::fs::write(&file, "0123456789").unwrap();
        assert_eq!(whole(&file, 10).unwrap(), b"0123456789");
        assert!(whole(&file, 9).is_err());
        assert_eq!(tail(&file, 3).unwrap(), "789");
        assert_eq!(tail(&file, 99).unwrap(), "0123456789");
        assert!(open(&d).is_err(), "a folder");
        let none = open(&d.join("b")).unwrap_err();
        assert_eq!(none.kind(), ErrorKind::NotFound);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&file, d.join("link")).unwrap();
            let why = open(&d.join("link")).unwrap_err();
            assert_eq!(why.to_string(), "it is a link");
            assert!(whole(Path::new("/dev/zero"), 10).is_err());
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
