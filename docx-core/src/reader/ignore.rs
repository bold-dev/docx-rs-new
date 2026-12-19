use std::io::Read;
use std::str::FromStr;

use xml::reader::{EventReader, XmlEvent};

use super::*;

pub(crate) fn ignore_element<R: Read>(
    el: XMLElement,
    ignore: XMLElement,
    r: &mut EventReader<R>,
) -> Result<(), ReaderError> {
    if ignore != el {
        return Ok(());
    }
    loop {
        match r.next() {
            Ok(XmlEvent::EndElement { name, .. }) => {
                if XMLElement::from_str(&name.local_name).unwrap() == ignore {
                    return Ok(());
                }
            }
            Ok(XmlEvent::EndDocument) => return Err(ReaderError::XMLReadError),
            Err(_) => return Err(ReaderError::XMLReadError),
            Ok(_) => {}
        }
    }
}
