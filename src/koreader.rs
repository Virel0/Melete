//! Which book file KOReader means. KOReader names a document by the MD5 of samples of its bytes
//! (its "partial MD5"), so Melete reads the same samples of each book file once, as the file
//! was then (its size and last change), and finds the edition a synced position is for. Only
//! files KOReader opens as they are (EPUB, PDF and CBZ) are named; a comic that's a folder of
//! images has no such name. The protocol is written here from its description; nothing of
//! KOReader's or its sync server's code is copied.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use md5::{Digest, Md5};

mod naming;
pub use naming::*;

/// How many bytes each sample is, and how far apart they grow: one at the start, then at 1 KiB,
/// 4 KiB, 16 KiB and so on, each four times further, up to 1 GiB.
const SAMPLE: u64 = 1024;
const SAMPLES: u32 = 12;

/// The offset of sample `i`: the first at the start of the file (KOReader shifts 1 KiB by a
/// negative amount there, which comes to 0), then 1 KiB × 4^(i - 1).
fn sample_at(i: u32) -> u64 {
    if i == 0 { 0 } else { SAMPLE << (2 * (i - 1)) }
}

/// KOReader's partial MD5 of the file at `path`, as lowercase hex: the MD5 of up to 1 KiB at
/// each sample's offset, stopping at the first that's past the end. Blocking.
pub fn partial_md5(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut md5 = Md5::new();
    let mut sample = Vec::with_capacity(SAMPLE as usize);
    for i in 0..SAMPLES {
        file.seek(SeekFrom::Start(sample_at(i)))?;
        sample.clear();
        (&mut file).take(SAMPLE).read_to_end(&mut sample)?;
        if sample.is_empty() {
            break;
        }
        md5.update(&sample);
    }
    Ok(md5.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Whether `document` looks like a KOReader document name: 32 hex digits.
pub fn is_document(document: &str) -> bool {
    document.len() == 32 && document.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests;
