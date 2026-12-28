//! Pieria prefers an MP4's extended language to the code in the media
//! header. Even a three-letter result can disagree with ffprobe. A
//! library scan or import needs the reference check if the tag is present.
use super::{Failure, MediaSource};
use std::ops::Range;

struct Atom {
    kind: [u8; 4],
    body: Range<u64>,
}

async fn header(file: &dyn MediaSource, at: u64) -> Result<[u8; 8], Failure> {
    file.read_at(at, 8)
        .await
        .map_err(|_| Failure::Read)?
        .try_into()
        .map_err(|_| Failure::Read)
}

/// Walk only the headers on the way to the language tags. Skip the
/// media and sample tables. Limit reads across all levels together.
async fn children(
    file: &dyn MediaSource,
    mut span: Range<u64>,
    left: &mut usize,
) -> Result<Vec<Atom>, Failure> {
    let mut atoms = Vec::new();
    while !span.is_empty() {
        *left = left.checked_sub(1).ok_or(Failure::TooLarge)?;
        let remaining = span.end - span.start;
        if remaining < 8 {
            return Err(Failure::Invalid);
        }
        let bytes = header(file, span.start).await?;
        let (length, kind) = bytes.split_first_chunk::<4>().ok_or(Failure::Invalid)?;
        let (size, prefix) = match u32::from_be_bytes(*length) {
            0 => return Err(Failure::Unsupported),
            1 if remaining < 16 => return Err(Failure::Invalid),
            1 => (u64::from_be_bytes(header(file, span.start + 8).await?), 16),
            size => (u64::from(size), 8),
        };
        if size < prefix || size > remaining {
            return Err(Failure::Invalid);
        }
        atoms.push(Atom {
            kind: kind.try_into().map_err(|_| Failure::Invalid)?,
            body: span.start + prefix..span.start + size,
        });
        span.start += size;
    }
    Ok(atoms)
}

fn one(atoms: &[Atom], kind: &[u8; 4]) -> Result<Range<u64>, Failure> {
    let mut matches = atoms.iter().filter(|atom| &atom.kind == kind);
    let first = matches.next().ok_or(Failure::Unsupported)?;
    if matches.next().is_some() {
        return Err(Failure::Unsupported);
    }
    Ok(first.body.clone())
}

/// Require an ordinary movie with one or two media headers and no extended tags.
pub(in crate::probe::pieria) async fn check(file: &dyn MediaSource) -> Result<(), Failure> {
    let mut left = 128;
    let atoms = children(file, 0..file.size(), &mut left).await?;
    let movie = children(file, one(&atoms, b"moov")?, &mut left).await?;
    let tracks = movie.iter().filter(|a| &a.kind == b"trak");
    if !(1..=2).contains(&tracks.clone().count())
        || atoms.iter().any(|a| &a.kind == b"moof")
        || movie.iter().any(|a| &a.kind == b"mvex")
    {
        return Err(Failure::Unsupported);
    }
    for track in tracks {
        let fields = children(file, track.body.clone(), &mut left).await?;
        let media = children(file, one(&fields, b"mdia")?, &mut left).await?;
        one(&media, b"mdhd")?;
        if media.iter().any(|a| &a.kind == b"elng") {
            return Err(Failure::Unsupported);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let len = 8 + body.len() as u32;
        [&len.to_be_bytes()[..], kind, body].concat()
    }

    async fn verify(bytes: &[u8]) -> Result<(), Failure> {
        let part = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(part.path(), bytes).unwrap();
        let file = crate::media_source::local(part.path()).await.unwrap();
        check(file.as_ref()).await
    }

    #[tokio::test]
    async fn only_media_language_tags_matter_and_the_walk_is_bounded() {
        let track = |body: &[u8]| atom(b"trak", &atom(b"mdia", body));
        let mdhd = atom(b"mdhd", &[0; 24]);
        let language = atom(b"elng", b"\0\0\0\0eng\0");
        let simple = atom(b"moov", &track(&mdhd));
        let extended = atom(
            b"moov",
            &[track(&mdhd), track(&[mdhd, language.clone()].concat())].concat(),
        );
        let mut large = b"\0\0\0\x01mdat".to_vec();
        large.extend_from_slice(&(16 + language.len() as u64).to_be_bytes());
        large.extend(language);
        verify(&[large, simple.clone()].concat()).await.unwrap();
        assert_eq!(verify(&extended).await, Err(Failure::Unsupported));
        assert_eq!(verify(&simple.repeat(2)).await, Err(Failure::Unsupported));
        assert_eq!(
            verify(&[atom(b"moof", &[]), simple.clone()].concat()).await,
            Err(Failure::Unsupported)
        );
        assert_eq!(
            verify(&simple[..simple.len() - 1]).await,
            Err(Failure::Invalid)
        );
        assert_eq!(
            verify(&[atom(b"free", &[]).repeat(128), simple].concat()).await,
            Err(Failure::TooLarge)
        );
    }
}
