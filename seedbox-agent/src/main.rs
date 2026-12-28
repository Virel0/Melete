//! One verified file per SSH stdin/stdout session. No catalog, credentials,
//! network client, logging, database or media writes.
#![forbid(unsafe_code)]

use rustix::fs::{Mode, OFlags, openat};
use sha1::{Digest, Sha1};
use sha2::Sha256;
use std::{
    fs::File,
    io::{self, ErrorKind, Read, Write},
    os::unix::fs::{FileExt, MetadataExt},
    sync::mpsc,
    time::Duration,
};

const HELLO: &[u8; 5] = b"MSBA\x03";
const MAX_PIECE: usize = 8 * 1024 * 1024;
const FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK)
    .union(OFlags::CLOEXEC);

fn bad() -> io::Error {
    ErrorKind::InvalidData.into()
}

fn take<const N: usize>(input: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn name(input: &mut impl Read) -> io::Result<String> {
    let n = u16::from_be_bytes(take(input)?) as usize;
    if !(1..=4096).contains(&n) {
        return Err(bad());
    }
    let mut data = vec![0; n];
    input.read_exact(&mut data)?;
    String::from_utf8(data).map_err(|_| bad())
}

// Walk by directory descriptor, never following a symlink in a parent or
// the final component. No path is ever reopened when seeking.
fn walk(mut dir: File, path: &str, directory: bool) -> io::Result<File> {
    if path.contains('\\') || path.chars().any(char::is_control) {
        return Err(bad());
    }
    let mut components = path.split('/').peekable();
    while let Some(part) = components.next() {
        if matches!(part, "" | "." | "..") {
            return Err(bad());
        }
        let flags = if directory || components.peek().is_some() {
            FLAGS | OFlags::DIRECTORY
        } else {
            FLAGS
        };
        dir = File::from(openat(&dir, part, flags, Mode::empty())?);
    }
    let meta = dir.metadata()?;
    if !directory && (!meta.is_file() || meta.nlink() != 1) {
        return Err(bad());
    }
    Ok(dir)
}

fn marker(root: &str) -> String {
    let hash: String = Sha256::digest(root.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("MSBA3 {hash}")
}

fn select(input: &mut impl Read, policy: &str) -> io::Result<(File, u64)> {
    if &take::<5>(input)? != HELLO {
        return Err(bad());
    }
    let root = name(input)?;
    let relative = name(input)?;
    let length = u64::from_be_bytes(take(input)?);
    if length == 0 || policy != marker(&root) {
        return Err(bad());
    }
    let dir = walk(
        File::open("/")?,
        root.strip_prefix('/').ok_or_else(bad)?,
        true,
    )?;
    let file = walk(dir, &relative, false)?;
    if file.metadata()?.len() > length {
        return Err(bad());
    }
    Ok((file, length))
}

fn serve(
    mut input: impl Read,
    mut output: impl Write,
    policy: &str,
    alive: impl Fn(),
) -> io::Result<()> {
    let (file, size) = select(&mut input, policy)?;
    output.write_all(HELLO)?;
    output.flush()?;
    let mut bytes = Vec::new();
    loop {
        let mut header = [0; 32];
        let n = input.read(&mut header)?;
        if n == 0 {
            return Ok(());
        }
        input.read_exact(&mut header[n..])?;
        let mut request = &header[..];
        let pos = u64::from_be_bytes(take(&mut request)?);
        let len = u32::from_be_bytes(take(&mut request)?);
        if len == 0 || len as usize > MAX_PIECE || u64::from(len) > size.saturating_sub(pos) {
            return Err(bad());
        }
        bytes.resize(len as usize, 0);
        if file.read_exact_at(&mut bytes, pos).is_ok() && Sha1::digest(&bytes).as_slice() == request
        {
            output.write_all(&len.to_be_bytes())?;
            output.write_all(&bytes)?;
        } else {
            output.write_all(&[0; 4])?;
        }
        output.flush()?;
        alive();
    }
}

fn run() -> io::Result<()> {
    let dir = File::open(".")?;
    let mut policy = walk(dir, "owner", false)?;
    let pin = take::<70>(&mut policy)?;
    let pin = std::str::from_utf8(&pin).map_err(|_| bad())?;
    // A dropped SSH connection cannot keep a blocked transfer alive.
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        loop {
            match rx.recv_timeout(Duration::from_secs(90)) {
                Ok(()) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => std::process::exit(1),
            }
        }
    });
    serve(io::stdin().lock(), io::stdout().lock(), pin, || {
        let _ = tx.try_send(());
    })
}

fn main() {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if args.len() == 1 && args[0] == "--check" {
        println!("MSBA3");
        return;
    }
    if args.len() != 1 || args[0] != "--stdio" || run().is_err() {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests;
