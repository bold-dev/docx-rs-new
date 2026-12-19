use std::cell::{Cell, RefCell};
use std::convert::TryInto;
use std::fmt;
use std::io::{Cursor, Read, Write};

use docx_rs::{
    read_docx, read_docx_with_check, CheckError, Docx, Paragraph, Pic, ReadCheck, ReaderError, Run,
};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

struct FnCheck<F>(F);

impl<F: Fn() -> Result<(), CheckError>> ReadCheck for FnCheck<F> {
    fn check(&self) -> Result<(), CheckError> {
        (self.0)()
    }

    fn check_can_hold(&self, _bytes: usize) -> Result<(), CheckError> {
        Ok(())
    }
}

struct Limit {
    bytes: usize,
    asked: RefCell<Vec<usize>>,
}

impl Limit {
    fn new(bytes: usize) -> Self {
        Self {
            bytes,
            asked: RefCell::new(vec![]),
        }
    }
}

impl ReadCheck for Limit {
    fn check(&self) -> Result<(), CheckError> {
        Ok(())
    }

    fn check_can_hold(&self, bytes: usize) -> Result<(), CheckError> {
        self.asked.borrow_mut().push(bytes);
        if bytes > self.bytes {
            return Err(Box::new(Stop("too big")));
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq)]
struct Stop(&'static str);

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Stop {}

fn hello() -> Vec<u8> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../hello.docx")).unwrap()
}

#[test]
fn a_check_that_passes_reads_the_same_document() {
    let buf = hello();
    let calls = Cell::new(0u32);

    let checked = read_docx_with_check(
        &buf,
        &FnCheck(|| {
            calls.set(calls.get() + 1);
            Ok(())
        }),
    )
    .unwrap();

    assert!(calls.get() > 0);
    assert_eq!(
        checked.json(),
        read_docx(&buf).unwrap().json(),
        "the check must not change what is read"
    );
}

#[test]
fn a_check_that_fails_aborts_the_read_with_its_error() {
    let buf = hello();

    let error = read_docx_with_check(&buf, &FnCheck(|| Err(CheckError::from(Stop("deadline")))))
        .err()
        .unwrap();

    let ReaderError::Aborted(source) = error else {
        panic!("expected the read to be aborted, got {:?}", error);
    };
    assert_eq!(source.downcast_ref::<Stop>(), Some(&Stop("deadline")));
}

#[test]
fn a_check_that_fails_part_way_through_stops_the_read() {
    let buf = hello();
    let calls = Cell::new(0u32);

    let result = read_docx_with_check(
        &buf,
        &FnCheck(|| {
            calls.set(calls.get() + 1);
            if calls.get() > 2 {
                Err(CheckError::from(Stop("budget")))
            } else {
                Ok(())
            }
        }),
    );

    assert!(matches!(result, Err(ReaderError::Aborted(_))));
}

fn rewrite_zip(buf: &[u8], edit: impl Fn(&str, Vec<u8>) -> Vec<u8>) -> Vec<u8> {
    let mut archive = ZipArchive::new(Cursor::new(buf)).unwrap();
    let mut out = ZipWriter::new(Cursor::new(vec![]));
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).unwrap();
        let name = file.name().unwrap().to_string();
        let mut data = vec![];
        file.read_to_end(&mut data).unwrap();
        out.start_file(&name, SimpleFileOptions::default()).unwrap();
        out.write_all(&edit(&name, data)).unwrap();
    }
    out.finish().unwrap().into_inner()
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn png_claiming_dimensions(png: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut patched = png.to_vec();
    patched[16..20].copy_from_slice(&width.to_be_bytes());
    patched[20..24].copy_from_slice(&height.to_be_bytes());
    let crc = crc32(&patched[12..29]);
    patched[29..33].copy_from_slice(&crc.to_be_bytes());
    patched
}

fn docx_with_image() -> (Vec<u8>, Vec<u8>) {
    let mut png = Cursor::new(vec![]);
    image::DynamicImage::new_rgba8(2, 2)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let png = png.into_inner();
    let mut docx = Cursor::new(vec![]);
    Docx::new()
        .add_paragraph(Paragraph::new().add_run(Run::new().add_image(Pic::new(&png))))
        .build()
        .pack(&mut docx)
        .unwrap();
    (docx.into_inner(), png)
}

#[test]
fn a_part_larger_than_the_check_allows_is_refused_before_it_is_inflated() {
    let padded = rewrite_zip(&hello(), |name, mut data| {
        if name == "word/document.xml" {
            data.extend(std::iter::repeat(b' ').take(64 * 1024 * 1024));
        }
        data
    });
    let limit = Limit::new(8 * 1024 * 1024);

    let error = read_docx_with_check(&padded, &limit).err().unwrap();

    let ReaderError::Aborted(source) = error else {
        panic!("expected the read to be aborted, got {:?}", error);
    };
    assert_eq!(source.downcast_ref::<Stop>(), Some(&Stop("too big")));
    assert!(limit
        .asked
        .borrow()
        .iter()
        .any(|bytes| *bytes > 64 * 1024 * 1024));
}

#[test]
fn a_part_that_fits_is_read_in_full() {
    let buf = hello();

    let checked = read_docx_with_check(&buf, &Limit::new(usize::MAX)).unwrap();

    assert_eq!(checked.json(), read_docx(&buf).unwrap().json());
}

#[test]
fn an_image_whose_pixels_do_not_fit_is_skipped() {
    let (docx, png) = docx_with_image();
    let huge = png_claiming_dimensions(&png, 4000, 4000);
    let docx = rewrite_zip(&docx, |name, data| {
        if name.starts_with("word/media/") {
            huge.clone()
        } else {
            data
        }
    });

    let limit = Limit::new(8 * 1024 * 1024);

    let read = read_docx_with_check(&docx, &limit).unwrap();

    assert!(read.images.is_empty());
    assert!(limit.asked.borrow().contains(&(4000 * 4000 * 4)));
}

#[test]
fn an_image_whose_pixels_fit_is_kept() {
    let (docx, _) = docx_with_image();

    let read = read_docx_with_check(&docx, &Limit::new(8 * 1024 * 1024)).unwrap();

    assert_eq!(read.images.len(), 1);
}

fn docx_with_document_xml(xml: &str) -> Vec<u8> {
    rewrite_zip(&hello(), |name, data| {
        if name == "word/document.xml" {
            xml.as_bytes().to_vec()
        } else {
            data
        }
    })
}

#[test]
fn a_check_that_fails_inside_an_ignored_element_aborts_promptly() {
    let body = "<w:p><w:r><w:rPr><w:rPrChange w:id=\"1\"><w:rPr>".to_string()
        + &"<w:b/>".repeat(100_000)
        + "</w:rPr></w:rPrChange></w:rPr><w:t>x</w:t></w:r></w:p>";
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
         <w:body>{body}</w:body></w:document>"
    );
    let docx = docx_with_document_xml(&xml);
    let calls = Cell::new(0u32);

    let result = read_docx_with_check(
        &docx,
        &FnCheck(|| {
            calls.set(calls.get() + 1);
            if calls.get() > 8 {
                Err(CheckError::from(Stop("deadline")))
            } else {
                Ok(())
            }
        }),
    );

    assert!(matches!(result, Err(ReaderError::Aborted(_))));
    assert!(calls.get() <= 9);
}

#[test]
fn a_part_whose_declared_size_is_understated_is_an_error() {
    let docx = hello();
    let mut patched = docx.clone();
    let name = b"word/document.xml";
    let mut found = 0;
    for at in 0..patched.len() - 46 {
        if &patched[at..at + 4] == b"PK\x01\x02" {
            let name_len = u16::from_le_bytes([patched[at + 28], patched[at + 29]]) as usize;
            if &patched[at + 46..at + 46 + name_len] == name {
                let size = u32::from_le_bytes(patched[at + 24..at + 28].try_into().unwrap());
                patched[at + 24..at + 28].copy_from_slice(&(size / 2).to_le_bytes());
                found += 1;
            }
        }
    }
    assert_eq!(found, 1);

    let result = read_docx_with_check(&patched, &Limit::new(usize::MAX));

    assert!(
        matches!(
            result,
            Err(ReaderError::PartSizeError) | Err(ReaderError::XMLReadError)
        ),
        "{:?}",
        result.err()
    );
}
