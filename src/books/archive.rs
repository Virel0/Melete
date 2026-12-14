//! Reading files out of a ZIP archive (an EPUB or a CBZ) that may be hostile. The archive's
//! directory is sized up before it's parsed, so one listing millions of entries is refused
//! without reading them; only entries whose names stay inside the archive are seen; and each
//! entry is read into memory with a cap, refusing one that's bigger than allowed or holds more
//! than it says. Nothing is ever unpacked to disk.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context, bail};

/// Most entries an archive may list: a long manga volume has a few hundred pages, an EPUB a
/// few thousand files at most.
pub const MOST_ENTRIES: u64 = 20_000;
/// Largest archive directory read, in bytes.
const MOST_DIRECTORY: u64 = 16 << 20;
/// Largest the end of an archive that holds its directory's location can be: its own 22 bytes,
/// a comment of up to 64 KiB, and ZIP64's locator before it.
const MOST_TAIL: u64 = 22 + 0xFFFF + 20;

/// An archive open for reading.
pub struct Archive {
    zip: zip::ZipArchive<BufReader<File>>,
    /// Each file's name, when it's safe (see [`safe_name`]), by its index in the archive.
    names: Vec<Option<String>>,
}

impl Archive {
    /// Opens the archive at `path`, refusing one that isn't a ZIP or lists too much.
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let mut file = File::open(path)?;
        size_up(&mut file)?;
        let zip = zip::ZipArchive::new(BufReader::new(file)).context("not a ZIP archive")?;
        if zip.len() as u64 > MOST_ENTRIES {
            bail!("the archive lists more than {MOST_ENTRIES} files");
        }
        let names = (0..zip.len())
            .map(|i| {
                zip.name_for_index(i)
                    .and_then(Result::ok)
                    .and_then(|name| safe_name(&name))
            })
            .collect();
        Ok(Self { zip, names })
    }

    /// The archive's files whose names are safe, in the archive's order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.names.iter().flatten().map(String::as_str)
    }

    /// Whether the archive holds a file of this name.
    pub fn contains(&self, name: &str) -> bool {
        self.index(name).is_some()
    }

    fn index(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n.as_deref() == Some(name))
    }

    /// Reads the file `name` whole, refusing one encrypted, bigger than `most` bytes once
    /// uncompressed, or holding more than its entry says.
    pub fn read(&mut self, name: &str, most: u64) -> anyhow::Result<Vec<u8>> {
        let index = self
            .index(name)
            .with_context(|| format!("the archive has no {name}"))?;
        let mut file = self
            .zip
            .by_index(index)
            .with_context(|| format!("reading {name}"))?;
        if file.encrypted() {
            bail!("{name} is encrypted");
        }
        let said = file.size();
        if said > most {
            bail!("{name} is {said} bytes once unpacked, more than {most} are read");
        }
        let mut out = Vec::with_capacity(usize::try_from(said).unwrap_or(0));
        (&mut file)
            .take(said + 1)
            .read_to_end(&mut out)
            .with_context(|| format!("reading {name}"))?;
        if out.len() as u64 > said {
            bail!("{name} holds more than its entry says");
        }
        Ok(out)
    }

    /// The first `most` bytes of the file `name` (all of it when it's shorter), refusing one
    /// encrypted: enough to read an image's size from its header without unpacking it whole.
    pub fn read_start(&mut self, name: &str, most: u64) -> anyhow::Result<Vec<u8>> {
        let index = self
            .index(name)
            .with_context(|| format!("the archive has no {name}"))?;
        let mut file = self
            .zip
            .by_index(index)
            .with_context(|| format!("reading {name}"))?;
        if file.encrypted() {
            bail!("{name} is encrypted");
        }
        let mut out = Vec::new();
        (&mut file)
            .take(most)
            .read_to_end(&mut out)
            .with_context(|| format!("reading {name}"))?;
        Ok(out)
    }
}

/// `name` as a path inside the archive, or None when it would leave it or isn't a file: no
/// absolute paths, no `..`, no backslashes or NULs, no folders.
pub fn safe_name(name: &str) -> Option<String> {
    if name.is_empty() || name.ends_with('/') || name.contains(['\\', '\0']) {
        return None;
    }
    if name.starts_with('/') {
        return None;
    }
    let mut parts = Vec::new();
    for part in name.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Reads the archive's end record (and ZIP64's, when there is one) and refuses an archive
/// whose directory lists too many entries or is too large to read.
fn size_up(file: &mut File) -> anyhow::Result<()> {
    let len = file.metadata()?.len();
    let tail_len = len.min(MOST_TAIL);
    file.seek(SeekFrom::Start(len - tail_len))?;
    let mut tail = vec![0; usize::try_from(tail_len)?];
    file.read_exact(&mut tail)?;
    let Some(end) = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|&i| tail[i..].starts_with(b"PK\x05\x06"))
    else {
        bail!("not a ZIP archive");
    };
    let u16_at = |at: usize| u64::from(u16::from_le_bytes([tail[at], tail[at + 1]]));
    let u32_at = |at: usize| {
        u64::from(u32::from_le_bytes([
            tail[at],
            tail[at + 1],
            tail[at + 2],
            tail[at + 3],
        ]))
    };
    let (mut entries, mut directory) = (u16_at(end + 10), u32_at(end + 12));
    if (entries == 0xFFFF || directory == 0xFFFF_FFFF)
        && end >= 20
        && tail[end - 20..].starts_with(b"PK\x06\x07")
    {
        let at = end - 20 + 8;
        let offset = u64::from_le_bytes(tail[at..at + 8].try_into()?);
        let mut record = [0; 56];
        file.seek(SeekFrom::Start(offset))?;
        file.read_exact(&mut record)
            .context("the archive's ZIP64 record can't be read")?;
        if !record.starts_with(b"PK\x06\x06") {
            bail!("the archive's ZIP64 record is damaged");
        }
        entries = u64::from_le_bytes(record[32..40].try_into()?);
        directory = u64::from_le_bytes(record[40..48].try_into()?);
    }
    if entries > MOST_ENTRIES {
        bail!("the archive lists {entries} files, more than {MOST_ENTRIES}");
    }
    if directory > MOST_DIRECTORY {
        bail!("the archive's list of files is too large to read");
    }
    file.seek(SeekFrom::Start(0))?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod testing {
    use std::io::Write;
    use std::path::Path;

    /// Writes a ZIP at `path` holding `files` (name, contents), deflated.
    pub(crate) fn zip(path: &Path, files: &[(&str, &[u8])]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, contents) in files {
            zip.start_file(*name, options).unwrap();
            zip.write_all(contents).unwrap();
        }
        zip.finish().unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_leave_the_archive_are_never_seen() {
        assert_eq!(
            safe_name("OEBPS/./text/c1.xhtml").as_deref(),
            Some("OEBPS/text/c1.xhtml")
        );
        for bad in [
            "../evil",
            "a/../../evil",
            "/etc/passwd",
            "a\\..\\b",
            "dir/",
            "",
            "a\0b",
        ] {
            assert_eq!(safe_name(bad), None, "{bad:?}");
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.cbz");
        testing::zip(&path, &[("../evil.jpg", b"x"), ("ok/01.jpg", b"y")]);
        let mut archive = Archive::open(&path).unwrap();
        assert!(!archive.contains("../evil.jpg") && archive.contains("ok/01.jpg"));
        assert_eq!(archive.names().collect::<Vec<_>>(), ["ok/01.jpg"]);
        assert!(archive.read("../evil.jpg", 10).is_err());
        assert_eq!(archive.read("ok/01.jpg", 10).unwrap(), b"y");
    }

    #[test]
    fn an_entry_bigger_than_allowed_is_refused_unread() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bomb.zip");
        // Ten megabytes of zeros deflate to a few kilobytes.
        let zeros = vec![0u8; 10 << 20];
        testing::zip(&path, &[("zeros", &zeros)]);
        assert!(std::fs::metadata(&path).unwrap().len() < 100 << 10);
        let mut archive = Archive::open(&path).unwrap();
        let err = archive.read("zeros", 1 << 20).unwrap_err();
        assert!(err.to_string().contains("more than"), "{err}");
        assert_eq!(archive.read("zeros", 16 << 20).unwrap().len(), 10 << 20);
    }

    #[test]
    fn an_entry_that_holds_more_than_it_says_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("liar.zip");
        let zeros = vec![0u8; 4096];
        testing::zip(&path, &[("zeros", &zeros)]);
        // Make the central directory claim 16 bytes, where the entry unpacks to 4096.
        let mut bytes = std::fs::read(&path).unwrap();
        let central = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        bytes[central + 24..central + 28].copy_from_slice(&16u32.to_le_bytes());
        std::fs::write(&path, bytes).unwrap();
        let mut archive = Archive::open(&path).unwrap();
        assert!(archive.read("zeros", 1 << 20).is_err());
    }

    #[test]
    fn an_archive_listing_too_many_files_is_refused_before_its_list_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("many.zip");
        testing::zip(&path, &[("a", b"a")]);
        let mut bytes = std::fs::read(&path).unwrap();
        let end = bytes.len() - 22;
        assert!(bytes[end..].starts_with(b"PK\x05\x06"));
        bytes[end + 8..end + 12].copy_from_slice(&[0xFF, 0xFE, 0xFF, 0xFE]);
        std::fs::write(&path, bytes).unwrap();
        let err = Archive::open(&path).err().unwrap();
        assert!(err.to_string().contains("more than"), "{err}");
        std::fs::write(&path, b"not a zip at all").unwrap();
        assert!(Archive::open(&path).is_err());
    }
}
