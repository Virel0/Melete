//! Accept a single v1 file only. Ignore trackers, web seeds and comments without
//! saving their values. A malformed or unsupported torrent can still download.
use super::*;
use sha2::Sha256;

const MAX_DEPTH: usize = 32;
struct Reader<'a>(&'a [u8]);

impl Manifest {
    pub(super) fn parse(data: &[u8], hash: &str) -> Option<Self> {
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
        let (mut size, mut piece_len, mut hashes, mut name) = (None, None, None, None);
        while let Some(key) = self.key(&mut previous)? {
            match key {
                b"files" | b"file tree" | b"meta version" | b"symlink path" | b"attr" => {
                    return None;
                }
                b"length" => size = Some(self.unsigned()?),
                b"piece length" => piece_len = Some(self.unsigned()?),
                b"pieces" => hashes = Some(self.string()?),
                b"name" => name = Some(self.string()?),
                _ => self.skip(0)?,
            }
        }
        let (size, piece_len, hashes, name) = (size?, piece_len?, hashes?, name?);
        if size == 0
            || !(16384..=16 * 1024 * 1024).contains(&piece_len)
            || name.is_empty()
            || name.len() > 512
            || name.contains(&b'/')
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
            name: Sha256::digest(name).into(),
            size,
            piece_len,
            hashes: hashes.into(),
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
