use std::cell::RefCell;
use std::io::{self, Cursor, Read};

use zip::ZipArchive;

/// What a caller's check returns to stop a read.
pub type CheckError = Box<dyn std::error::Error + Send + Sync>;

/// Lets the caller of `read_docx_with_check` stop a read.
pub trait ReadCheck {
    /// Called often while a document is read; an error stops the read.
    fn check(&self) -> Result<(), CheckError>;

    /// Called before one allocation of `bytes` whose size is known beforehand, such as an
    /// inflated zip part or a decoded image; an error stops the read, or skips the image.
    fn check_can_hold(&self, bytes: usize) -> Result<(), CheckError>;

    /// Called when an image is left out of the document, with the bytes its decoded
    /// pixels would take, or `None` when its dimensions could not be read.
    fn on_image_skipped(&self, _requested_bytes: Option<usize>) {}
}

/// Bytes read from an xml part between two calls of the caller's check.
const READS_BETWEEN_CHECKS: u32 = 8192;

/// Calls a caller's check while a document is read, and keeps the first error it
/// returned, so that a read that stopped, or an error inside the reader that
/// swallowed the stop, still ends in `ReaderError::Aborted`.
pub(crate) struct Checker<'a> {
    check: Option<&'a dyn ReadCheck>,
    aborted: RefCell<Option<CheckError>>,
}

impl<'a> Checker<'a> {
    pub(crate) fn none() -> Self {
        Self {
            check: None,
            aborted: RefCell::new(None),
        }
    }

    pub(crate) fn new(check: &'a dyn ReadCheck) -> Self {
        Self {
            check: Some(check),
            aborted: RefCell::new(None),
        }
    }

    pub(crate) fn is_checked(&self) -> bool {
        self.check.is_some()
    }

    pub(crate) fn on_image_skipped(&self, requested_bytes: Option<usize>) {
        if let Some(check) = self.check {
            check.on_image_skipped(requested_bytes);
        }
    }

    /// Fails once the check has failed, now or earlier.
    pub(crate) fn poll(&self) -> Result<(), super::ReaderError> {
        let Some(check) = self.check else {
            return Ok(());
        };
        if self.aborted.borrow().is_some() {
            return Err(super::ReaderError::Unknown);
        }
        match check.check() {
            Ok(()) => Ok(()),
            Err(error) => self.abort(error),
        }
    }

    pub(crate) fn abort<T>(&self, error: CheckError) -> Result<T, super::ReaderError> {
        *self.aborted.borrow_mut() = Some(error);
        Err(super::ReaderError::Unknown)
    }

    /// Whether the caller has room for `bytes` more. A refusal is returned, not recorded,
    /// so the caller decides whether it stops the read.
    pub(crate) fn can_hold(&self, bytes: usize) -> Result<(), CheckError> {
        match self.check {
            Some(check) => check.check_can_hold(bytes),
            None => Ok(()),
        }
    }

    /// Inflates a zip part after the caller has agreed to hold its declared size, and
    /// reads no more than that size.
    pub(crate) fn read_part(
        &self,
        archive: &mut ZipArchive<Cursor<&[u8]>>,
        name: &str,
    ) -> Result<Vec<u8>, super::ReaderError> {
        super::read_zip::read_part(archive, name, self)
    }

    pub(crate) fn take_aborted(&self) -> Option<CheckError> {
        self.aborted.borrow_mut().take()
    }

    /// Wraps the source of an xml part so that the check runs while it is parsed.
    pub(crate) fn reader<R: Read>(&'a self, inner: R) -> CheckedRead<'a, R> {
        CheckedRead {
            inner,
            checker: self,
            reads: 0,
        }
    }
}

pub(crate) struct CheckedRead<'a, R> {
    inner: R,
    checker: &'a Checker<'a>,
    reads: u32,
}

impl<R: Read> Read for CheckedRead<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.reads % READS_BETWEEN_CHECKS == 0 && self.checker.poll().is_err() {
            return Err(io::Error::new(
                io::ErrorKind::Other,
                "the read was stopped by its check",
            ));
        }
        self.reads = self.reads.wrapping_add(1);
        self.inner.read(buf)
    }
}
