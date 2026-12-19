use thiserror::Error;

#[derive(Error, Debug)]
pub enum ReaderError {
    #[error("Failed to read from zip.")]
    ZipError(#[from] zip::result::ZipError),
    #[error("Failed to parse int.")]
    NumError(#[from] std::num::ParseIntError),
    #[error("Failed to parse float.")]
    FloatError(#[from] std::num::ParseFloatError),
    #[error("Failed to convert type.")]
    TypeError(#[from] crate::types::TypeError),
    #[error("Failed to read xml.")]
    XMLReadError,
    #[error("Failed to find document.")]
    DocumentNotFoundError,
    #[error("Failed to find document rels.")]
    DocumentRelsNotFoundError,
    #[error("Failed to find styles.")]
    DocumentStylesNotFoundError,
    #[error("Failed to find numberings.")]
    DocumentNumberingsNotFoundError,
    #[error("Failed to find header or footer rels.")]
    HeaderOrFooterRelsNotFoundError,
    #[error("A zip part is larger than its declared size, or its size cannot be allocated.")]
    PartSizeError,
    #[error("The read was stopped by the caller's check.")]
    Aborted(#[source] super::check::CheckError),
    #[error("Unknown error")]
    Unknown,
}
