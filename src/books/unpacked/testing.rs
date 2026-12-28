//! RAR and 7-Zip archives for tests, their files not compressed: no free program writes RAR.

use std::path::Path;

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
            (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg())
        })
    })
}

/// A number as RAR 5 writes one: seven bits a byte, the lowest first.
fn number(mut n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    while n > 0x7f {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
    out
}

/// A RAR 5 archive holding `files`.
pub(crate) fn rar5(files: &[(&str, &[u8])]) -> Vec<u8> {
    let block = |header: Vec<u8>| {
        let sized = [number(header.len()), header].concat();
        [crc32(&sized).to_le_bytes().to_vec(), sized].concat()
    };
    let mut out = b"Rar!\x1a\x07\x01\x00".to_vec();
    out.extend(block(vec![1, 0, 0]));
    for (name, contents) in files {
        let header = [
            // A file, with data after its header; its sum is given.
            vec![2, 2],
            number(contents.len()),
            vec![4],
            number(contents.len()),
            number(0o100_644),
            crc32(contents).to_le_bytes().to_vec(),
            // Stored, by a Unix.
            vec![0, 1],
            number(name.len()),
            name.as_bytes().to_vec(),
        ];
        out.extend(block(header.concat()));
        out.extend(*contents);
    }
    out.extend(block(vec![5, 0, 0]));
    out
}

/// A RAR 4 archive holding `files`.
pub(crate) fn rar4(files: &[(&str, &[u8])]) -> Vec<u8> {
    let block = |kind: u8, flags: u16, rest: &[u8]| {
        let size = (rest.len() + 7) as u16;
        let header = [&[kind][..], &flags.to_le_bytes(), &size.to_le_bytes(), rest].concat();
        [&(crc32(&header) as u16).to_le_bytes()[..], &header].concat()
    };
    let mut out = b"Rar!\x1a\x07\x00".to_vec();
    out.extend(block(0x73, 0, &[0; 6]));
    for (name, contents) in files {
        let size = (contents.len() as u32).to_le_bytes();
        let header = [
            &size[..],
            &size,
            &[3],
            &crc32(contents).to_le_bytes(),
            &0x5a21_0000u32.to_le_bytes(),
            &[20, 0x30],
            &(name.len() as u16).to_le_bytes(),
            &0o100_644u32.to_le_bytes(),
            name.as_bytes(),
        ];
        out.extend(block(0x74, 0x8000, &header.concat()));
        out.extend(*contents);
    }
    out.extend(block(0x7b, 0x4000, &[]));
    out
}

/// A 7-Zip archive of the folder `folder`, written to `to`.
pub(crate) fn seven_zip(folder: &Path, to: &Path) {
    let status = std::process::Command::new(super::PROGRAM)
        .args(["--format", "7zip", "-c", "-f"])
        .arg(to)
        .arg("-C")
        .arg(folder)
        .arg(".")
        .status()
        .unwrap();
    assert!(status.success());
}
