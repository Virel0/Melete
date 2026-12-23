//! Accept a single file or an ordered set of v1 files. Ignore trackers, web seeds and comments without
//! saving their values. A malformed or unsupported torrent can still download.
use super::*;
use sha2::Sha256;

const MAX_DEPTH: usize = 32;
struct Reader<'a>(&'a [u8]);

impl Manifest {
    pub(crate) fn parse(data: &[u8], hash: &str) -> Option<Self> {
        if data.len() > 4 * 1024 * 1024 {
            return None;
        }
        let mut reader = Reader(data);
        reader.consume(b'd')?;
        let mut previous = None;
        let mut manifest = None;
        while let Some(key) = reader.key(&mut previous)? {
            if key == b"info" {
                manifest = Some(reader.info(hash)?);
            } else {
                reader.skip(0)?;
            }
        }
        reader.0.is_empty().then_some(manifest?)
    }
}

impl<'a> Reader<'a> {
    fn info(&mut self, hash: &str) -> Option<Manifest> {
        let start = self.0;
        self.consume(b'd')?;
        let mut previous = None;
        let mut files = None;
        let mut private = false;
        let (mut size, mut piece_len, mut hashes, mut name) = (None, None, None, None);
        while let Some(key) = self.key(&mut previous)? {
            match key {
                b"private" => {
                    private = !self.0.starts_with(b"i0e");
                    self.skip(0)?;
                }
                b"files" => files = Some(self.files()?),
                b"file tree" | b"meta version" | b"symlink path" | b"attr" => {
                    return None;
                }
                b"length" => size = Some(self.unsigned()?),
                b"piece length" => piece_len = Some(self.unsigned()?),
                b"pieces" => hashes = Some(self.string()?),
                b"name" => name = Some(self.string()?),
                _ => self.skip(0)?,
            }
        }
        let (piece_len, hashes, name) = (piece_len?, hashes?, component(name?)?);
        let (size, files) = match (size, files) {
            (Some(size), None) => (
                size,
                vec![Part {
                    offset: 0,
                    size,
                    padding: false,
                    path: None,
                }],
            ),
            (None, Some(pair)) => pair,
            _ => return None,
        };
        if size == 0
            || !(16384..=16 * 1024 * 1024).contains(&piece_len)
            || size.div_ceil(piece_len) > 200_000
            || hashes.len() as u64 != size.div_ceil(piece_len) * 20
        {
            return None;
        }
        let raw = &start[..start.len() - self.0.len()];
        if Sha1::digest(raw)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
            != hash
        {
            return None;
        }
        Some(Manifest {
            private,
            name: Sha256::digest(name).into(),
            size,
            files,
            piece_len,
            hashes: hashes.into(),
        })
    }

    fn files(&mut self) -> Option<(u64, Vec<Part>)> {
        self.consume(b'l')?;
        let mut files = Vec::new();
        let mut paths = std::collections::HashSet::new();
        let mut total = 0u64;
        while self.consume(b'e').is_none() {
            if files.len() == 32768 {
                return None;
            }
            let file = self.file(total)?;
            if !paths.insert(file.path) {
                return None;
            }
            total = total.checked_add(file.size)?;
            files.push(file);
        }
        Some((total, files))
    }

    fn file(&mut self, offset: u64) -> Option<Part> {
        self.consume(b'd')?;
        let mut previous = None;
        let (mut size, mut path, mut padding) = (None, None, false);
        while let Some(key) = self.key(&mut previous)? {
            match key {
                b"attr" => {
                    padding = match self.string()? {
                        b"p" => true,
                        b"" | b"x" | b"h" => false,
                        _ => return None,
                    }
                }
                b"symlink path" => return None,
                b"length" => size = Some(self.unsigned()?),
                b"path" => {
                    self.consume(b'l')?;
                    let mut relative = String::new();
                    while self.consume(b'e').is_none() {
                        if !relative.is_empty() {
                            relative.push('/');
                        }
                        relative.push_str(component(self.string()?)?);
                        if relative.len() > 4096 {
                            return None;
                        }
                    }
                    if relative.is_empty() {
                        return None;
                    }
                    path = Some(Sha256::digest(relative).into());
                }
                _ => self.skip(0)?,
            }
        }
        Some(Part {
            offset,
            size: size?,
            padding,
            path: Some(path?),
        })
    }

    fn consume(&mut self, byte: u8) -> Option<()> {
        self.0 = self.0.strip_prefix(&[byte])?;
        Some(())
    }

    // Dictionary keys in byte order, strictly increasing even in fields we ignore.
    fn key(&mut self, previous: &mut Option<&'a [u8]>) -> Option<Option<&'a [u8]>> {
        if self.consume(b'e').is_some() {
            return Some(None);
        }
        let key = self.string()?;
        if previous.is_some_and(|p| key <= p) {
            return None;
        }
        *previous = Some(key);
        Some(Some(key))
    }

    fn number(&mut self, end: u8) -> Option<u64> {
        let n = self.0.iter().take(21).position(|&b| b == end)?;
        let digits = self.0.get(..n)?;
        if n == 0
            || (n > 1 && digits.first() == Some(&b'0'))
            || !digits.iter().all(u8::is_ascii_digit)
        {
            return None;
        }
        self.0 = self.0.get(n + 1..)?;
        std::str::from_utf8(digits).ok()?.parse().ok()
    }

    fn unsigned(&mut self) -> Option<u64> {
        self.consume(b'i')?;
        self.number(b'e')
    }

    fn string(&mut self) -> Option<&'a [u8]> {
        let n = usize::try_from(self.number(b':')?).ok()?;
        let (bytes, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(bytes)
    }

    fn skip(&mut self, depth: usize) -> Option<()> {
        if depth >= MAX_DEPTH {
            return None;
        }
        match *self.0.first()? {
            b'd' => {
                self.consume(b'd')?;
                let mut previous = None;
                while self.key(&mut previous)?.is_some() {
                    self.skip(depth + 1)?;
                }
            }
            b'l' => {
                self.consume(b'l')?;
                while self.consume(b'e').is_none() {
                    self.skip(depth + 1)?;
                }
            }
            b'i' => {
                self.consume(b'i')?;
                let negative = self.consume(b'-').is_some();
                if self.number(b'e')? == 0 && negative {
                    return None;
                }
            }
            _ => {
                self.string()?;
            }
        }
        Some(())
    }
}

fn component(bytes: &[u8]) -> Option<&str> {
    let name = std::str::from_utf8(bytes).ok()?;
    (name.len() <= 512
        && !matches!(name, "" | "." | "..")
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control))
    .then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_set_has_one_unambiguous_safe_layout() {
        let one = "d6:lengthi3e4:pathl3:oneee";
        let read = |files: &str| {
            let torrent = format!(
                "d4:infod5:filesl{files}e4:name3:set12:piece lengthi16384e6:pieces20:abcdefghijklmnopqrstee"
            );
            let hash = crate::deluge::torrent_hash(torrent.as_bytes()).unwrap();
            Manifest::parse(torrent.as_bytes(), &hash)
        };
        let m = read(one).unwrap();
        assert!(m.matches(0, "set/one", 3));
        assert!(!m.matches(0, "other/one", 3));
        assert!(!m.matches(0, "set/one", 4));
        assert!(!m.matches(1, "set/one", 3));
        for files in [
            "".into(),
            one.repeat(2),
            one.replace("3:one", "2:.."),
            one.replace("3:one", "3:a/b"),
            one.replace("3:one", ""),
            one.replace("3:one", "3:a\\b"),
            one.replace("6:length", "4:attr2:pl6:length"),
            one.replace("6:length", "4:attr1:l6:length"),
            one.replace("3:onee", "3:onee12:symlink pathl3:twoe"),
            format!("{one}d6:lengthi18446744073709551615e4:pathl3:twoee"),
        ] {
            assert!(read(&files).is_none());
        }
    }
}
