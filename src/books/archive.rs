//! Reading files out of a ZIP archive (an EPUB or a CBZ) that may be hostile. The archive's
//! directory is sized up before it's parsed, so one listing millions of entries is refused
//! without reading them; only entries whose names stay inside the archive are seen; and each
//! entry is read into memory with a cap, refusing one that's bigger than allowed or holds more
//! than it says. An archive whose entries overlap is refused, and all that's unpacked from one
//! opened archive is capped too. Nothing is ever unpacked to disk.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, bail};

/// Most entries an archive may list: a long manga volume has a few hundred pages, an EPUB a
/// few thousand files at most.
pub const MOST_ENTRIES: u64 = 20_000;
/// Largest archive directory read, in bytes.
const MOST_DIRECTORY: u64 = 16 << 20;
/// Most bytes unpacked from one opened archive, all its entries together: a scan reads the start
/// of each page, and the whole of a few.
const MOST_UNPACKED: u64 = 512 << 20;
/// Most bytes unpacked to see whether an archive is sound.
const MOST_SUMMED: u64 = 8 << 30;
/// Smallest an entry's own header in the archive can be, before its name.
const LOCAL_HEADER: u64 = 30;
/// Largest the end of an archive that holds its directory's location can be: its own 22 bytes,
/// a comment of up to 64 KiB, and ZIP64's locator before it.
const MOST_TAIL: u64 = 22 + 0xFFFF + 20;

/// An open file read from a place of its own, so several can read the same one at once.
struct Shared {
    file: Arc<File>,
    at: u64,
}

impl Read for Shared {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let read = self.file.read_at(buffer, self.at)?;
        self.at += read as u64;
        Ok(read)
    }
}

impl Seek for Shared {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let from = |base: u64, by: i64| base.checked_add_signed(by);
        self.at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => from(self.at, by),
            SeekFrom::End(by) => from(self.file.metadata()?.len(), by),
        }
        .ok_or(std::io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

/// An archive open for reading.
pub struct Archive {
    zip: zip::ZipArchive<BufReader<Shared>>,
    /// Each file's name, when it's safe (see [`safe_name`]), by its index in the archive.
    names: Vec<Option<String>>,
    /// Bytes that may still be unpacked from it.
    left: u64,
}

impl Archive {
    /// Opens the archive at `path`, refusing one that isn't a ZIP or lists too much.
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        Self::from_file(Arc::new(File::open(path)?))
    }

    /// Opens the archive in `file`, as [`Archive::open`] does.
    pub fn from_file(file: Arc<File>) -> anyhow::Result<Self> {
        let mut file = Shared { file, at: 0 };
        size_up(&mut file)?;
        let zip = zip::ZipArchive::new(BufReader::new(file)).context("not a ZIP archive")?;
        if zip.len() as u64 > MOST_ENTRIES {
            bail!("the archive lists more than {MOST_ENTRIES} files");
        }
        refuse_overlaps(&zip)?;
        let names = (0..zip.len())
            .map(|i| {
                zip.name_for_index(i)
                    .and_then(Result::ok)
                    .and_then(|name| safe_name(&name))
            })
            .collect();
        Ok(Self {
            zip,
            names,
            left: MOST_UNPACKED,
        })
    }

    /// The same archive with only `bytes` left to unpack.
    #[cfg(test)]
    fn with_budget(mut self, bytes: u64) -> Self {
        self.left = bytes;
        self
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
        if said > self.left {
            bail!("the archive unpacks to more than {MOST_UNPACKED} bytes");
        }
        let mut out = Vec::with_capacity(usize::try_from(said).unwrap_or(0));
        (&mut file)
            .take(said + 1)
            .read_to_end(&mut out)
            .with_context(|| format!("reading {name}"))?;
        if out.len() as u64 > said {
            bail!("{name} holds more than its entry says");
        }
        self.left -= out.len() as u64;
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
        let cap = most.min(self.left);
        let mut out = Vec::new();
        (&mut file)
            .take(cap)
            .read_to_end(&mut out)
            .with_context(|| format!("reading {name}"))?;
        self.left -= out.len() as u64;
        if cap < most && out.len() as u64 == cap {
            bail!("the archive unpacks to more than {MOST_UNPACKED} bytes");
        }
        Ok(out)
    }
}

/// Whether every file in the archive at `path` unpacks to what was put in, by the sums kept
/// with them; a RAR or a 7-Zip is unpacked for it. What can't be told (encrypted, or packed in a way that isn't read) counts as
/// sound, as does what's past [`MOST_SUMMED`].
///
/// # Errors
///
/// The file couldn't be read.
pub fn sound(path: &Path) -> std::io::Result<bool> {
    use std::io::ErrorKind;
    let mut archive = match super::unpacked::open(path) {
        Ok(archive) => archive,
        Err(err) if super::unpacked::not_now(&err) => {
            return Err(std::io::Error::other(format!("{err:#}")));
        }
        // It was read when it was new, so it's damage unless the disk refused.
        Err(err) => {
            let refused = err
                .chain()
                .filter_map(|e| e.downcast_ref::<std::io::Error>())
                .find_map(std::io::Error::raw_os_error);
            return refused.map_or(Ok(false), |code| {
                Err(std::io::Error::from_raw_os_error(code))
            });
        }
    };
    let mut left = MOST_SUMMED;
    for i in 0..archive.zip.len() {
        let Ok(mut file) = archive.zip.by_index(i) else {
            continue;
        };
        if file.encrypted() {
            continue;
        }
        match std::io::copy(&mut (&mut file).take(left), &mut std::io::sink()) {
            Ok(unpacked) => left -= unpacked,
            Err(err)
                if matches!(
                    err.kind(),
                    ErrorKind::InvalidData
                        | ErrorKind::InvalidInput
                        | ErrorKind::UnexpectedEof
                        | ErrorKind::Other
                ) =>
            {
                return Ok(false);
            }
            Err(err) => return Err(err),
        }
        if left == 0 {
            break;
        }
    }
    Ok(true)
}

/// Refuses an archive whose entries overlap: each entry's header and packed data must end
/// before the next entry (or the directory) starts. Entries sharing their data would let a small
/// archive unpack the same bytes many times over.
fn refuse_overlaps(zip: &zip::ZipArchive<BufReader<Shared>>) -> anyhow::Result<()> {
    let mut spans = Vec::with_capacity(zip.len());
    for i in 0..zip.len() {
        let entry = zip.by_index_data(i)?;
        spans.push((entry.header_start(), entry.compressed_size()));
    }
    spans.sort_unstable();
    let starts = spans
        .iter()
        .skip(1)
        .map(|&(start, _)| start)
        .chain([zip.central_directory_start()]);
    for (&(start, packed), next) in spans.iter().zip(starts) {
        if start.saturating_add(LOCAL_HEADER).saturating_add(packed) > next {
            bail!("the archive's files overlap");
        }
    }
    Ok(())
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
/// whose directory lists too many entries or is too large to read. The record checked must be
/// the one the ZIP reader then uses: the last in the file, whole and consistent (its comment
/// ends the file, its directory ends where it starts and begins with an entry, one disk). The
/// reader skips a record that fails its own checks and looks further back, so a small fake
/// record after a real directory of millions of entries is refused here, not trusted.
fn size_up(file: &mut (impl Read + Seek)) -> anyhow::Result<()> {
    let len = file.seek(SeekFrom::End(0))?;
    let tail_len = len.min(MOST_TAIL);
    let tail_start = len - tail_len;
    file.seek(SeekFrom::Start(tail_start))?;
    let mut tail = vec![0; usize::try_from(tail_len)?];
    file.read_exact(&mut tail)?;
    let Some(end) = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|&i| tail[i..].starts_with(b"PK\x05\x06"))
    else {
        bail!("not a ZIP archive");
    };
    let damaged = "the archive's end record is damaged";
    let u16_at = |at: usize| u64::from(u16::from_le_bytes([tail[at], tail[at + 1]]));
    let u32_at = |at: usize| {
        u64::from(u32::from_le_bytes([
            tail[at],
            tail[at + 1],
            tail[at + 2],
            tail[at + 3],
        ]))
    };
    if end as u64 + 22 + u16_at(end + 20) != tail_len {
        bail!(damaged);
    }
    let (on_disk, total) = (u16_at(end + 8), u16_at(end + 10));
    let (size, offset) = (u32_at(end + 12), u32_at(end + 16));
    let (entries, directory, directory_at, directory_end) =
        if total == 0xFFFF || size == 0xFFFF_FFFF || offset == 0xFFFF_FFFF {
            // ZIP64: its locator just before, pointing at its record just before that.
            if end < 20 || !tail[end - 20..].starts_with(b"PK\x06\x07") {
                bail!(damaged);
            }
            let locator = end - 20;
            let record_at = u64::from_le_bytes(tail[locator + 8..locator + 16].try_into()?);
            if u32_at(locator + 4) != 0
                || u32_at(locator + 16) > 1
                || record_at.checked_add(56) != Some(tail_start + locator as u64)
            {
                bail!(damaged);
            }
            let mut record = [0; 56];
            file.seek(SeekFrom::Start(record_at))?;
            file.read_exact(&mut record)
                .context("the archive's ZIP64 record can't be read")?;
            let u64_at = |at: usize| {
                let mut bytes = [0; 8];
                bytes.copy_from_slice(&record[at..at + 8]);
                u64::from_le_bytes(bytes)
            };
            if !record.starts_with(b"PK\x06\x06")
                || u64_at(4) != 44
                || record[16..24] != [0; 8]
                || u64_at(24) != u64_at(32)
            {
                bail!("the archive's ZIP64 record is damaged");
            }
            (u64_at(32), u64_at(40), u64_at(48), record_at)
        } else {
            if u32_at(end + 4) != 0 || on_disk != total {
                bail!(damaged);
            }
            (total, size, offset, tail_start + end as u64)
        };
    if entries > MOST_ENTRIES {
        bail!("the archive lists {entries} files, more than {MOST_ENTRIES}");
    }
    if directory > MOST_DIRECTORY {
        bail!("the archive's list of files is too large to read");
    }
    // Each entry in the directory takes at least 46 bytes.
    if directory_at.checked_add(directory) != Some(directory_end) || directory < entries * 46 {
        bail!(damaged);
    }
    if entries > 0 {
        let mut first = [0; 4];
        file.seek(SeekFrom::Start(directory_at))?;
        file.read_exact(&mut first)?;
        if &first != b"PK\x01\x02" {
            bail!(damaged);
        }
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
    fn all_an_archive_unpacks_is_capped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("many.cbz");
        let zeros = vec![0u8; 1 << 20];
        let names = ["1", "2", "3", "4"];
        let files: Vec<(&str, &[u8])> = names.iter().map(|n| (*n, &zeros[..])).collect();
        testing::zip(&path, &files);
        let mut archive = Archive::open(&path).unwrap().with_budget(3 << 20);
        assert_eq!(archive.read_start("1", 1 << 10).unwrap().len(), 1 << 10);
        assert_eq!(archive.read("2", 2 << 20).unwrap().len(), 1 << 20);
        assert_eq!(archive.read("3", 2 << 20).unwrap().len(), 1 << 20);
        let err = archive.read("4", 2 << 20).unwrap_err();
        assert!(err.to_string().contains("unpacks to more"), "{err}");
        let err = archive.read_start("4", 1 << 20).unwrap_err();
        assert!(err.to_string().contains("unpacks to more"), "{err}");
        // Each opening has its own budget.
        assert!(Archive::open(&path).unwrap().read("4", 2 << 20).is_ok());
    }

    #[test]
    fn an_archive_whose_files_overlap_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("overlap.cbz");
        testing::zip(&path, &[("01.jpg", &[7; 4096]), ("02.jpg", &[7; 4096])]);
        assert!(Archive::open(&path).is_ok());
        // Point the second entry at the first one's data.
        let mut bytes = std::fs::read(&path).unwrap();
        let central: Vec<usize> = bytes
            .windows(4)
            .enumerate()
            .filter(|(_, w)| *w == b"PK\x01\x02")
            .map(|(i, _)| i)
            .collect();
        assert_eq!(central.len(), 2);
        bytes[central[1] + 42..central[1] + 46].copy_from_slice(&0u32.to_le_bytes());
        std::fs::write(&path, bytes).unwrap();
        let err = Archive::open(&path).err().unwrap();
        assert!(err.to_string().contains("overlap"), "{err}");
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

    #[test]
    fn a_fake_end_record_after_a_real_directory_is_refused_before_it_is_read() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cloaked.cbz");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for i in 0..=MOST_ENTRIES {
            zip.start_file(i.to_string(), stored).unwrap();
        }
        zip.finish().unwrap();
        // A one-entry end record on a second disk: the ZIP reader skips it and reads the real
        // directory before it, of more entries than allowed.
        let mut fake = b"PK\x05\x06".to_vec();
        fake.extend_from_slice(&1u16.to_le_bytes());
        fake.extend_from_slice(&0u16.to_le_bytes());
        fake.extend_from_slice(&1u16.to_le_bytes());
        fake.extend_from_slice(&1u16.to_le_bytes());
        fake.extend_from_slice(&46u32.to_le_bytes());
        fake.extend_from_slice(&0u32.to_le_bytes());
        fake.extend_from_slice(&0u16.to_le_bytes());
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(&fake)
            .unwrap();
        let read = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
        assert_eq!(
            read.len() as u64,
            MOST_ENTRIES + 1,
            "the reader skips the fake"
        );
        let err = size_up(&mut std::fs::File::open(&path).unwrap()).unwrap_err();
        assert!(err.to_string().contains("damaged"), "{err}");
        assert!(Archive::open(&path).is_err());
    }

    #[test]
    fn an_archive_with_a_comment_or_no_files_opens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("commented.cbz");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        zip.set_comment("PK\x05\x06 in a comment").unwrap();
        zip.start_file("01.jpg", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.finish().unwrap();
        assert!(Archive::open(&path).unwrap().contains("01.jpg"));
        let empty = dir.path().join("empty.cbz");
        zip::ZipWriter::new(std::fs::File::create(&empty).unwrap())
            .finish()
            .unwrap();
        assert!(Archive::open(&empty).is_ok());
    }
}
