use std::convert::TryFrom;
use std::io::{Cursor, Read};

use super::check::Checker;
use super::ReaderError;

pub fn read_zip(
    archive: &mut zip::read::ZipArchive<Cursor<&[u8]>>,
    name: &str,
) -> Result<Vec<u8>, ReaderError> {
    read_part(archive, name, &Checker::none())
}

pub(crate) fn read_part(
    archive: &mut zip::read::ZipArchive<Cursor<&[u8]>>,
    name: &str,
    checker: &Checker,
) -> Result<Vec<u8>, ReaderError> {
    let p = name.to_owned();
    // Archives zipped on Windows keep '\' in paths, replace them to avoid zip error.
    let mut p = str::replace(&p, "\\", "/");
    if p.starts_with('/') {
        p.remove(0);
    }
    let xml = archive.by_name(&p)?;
    let declared = xml.size();
    let mut data = Vec::new();
    if checker.is_checked() {
        let declared_len = usize::try_from(declared)
            .ok()
            .filter(|len| isize::try_from(*len).is_ok())
            .ok_or(ReaderError::PartSizeError)?;
        checker.poll()?;
        if let Err(error) = checker.can_hold(declared_len) {
            return checker.abort(error);
        }
        data.try_reserve_exact(declared_len)
            .map_err(|_| ReaderError::PartSizeError)?;
        xml.take(declared.saturating_add(1))
            .read_to_end(&mut data)
            .map_err(|_| ReaderError::XMLReadError)?;
        if data.len() > declared_len {
            return Err(ReaderError::PartSizeError);
        }
    } else {
        let mut xml = xml;
        xml.read_to_end(&mut data)
            .map_err(|_| ReaderError::XMLReadError)?;
    }
    // Remove BOM
    if data.starts_with(&[0xef, 0xbb, 0xbf]) {
        data.drain(..3);
    }
    Ok(data)
}
