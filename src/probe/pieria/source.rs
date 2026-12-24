//! A single open file for the lifetime of a probe. Give the command
//! its size and the bytes it requests. Keep the path and environment here.

use super::*;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, AsyncWrite, AsyncWriteExt};

// A long MP4's index is read several times over, and a fragmented one takes about three
// requests a fragment, so a film can need far more than its headers. The deadline bounds a probe
// long before these do on ordinary files.
const MAX_BYTES: u64 = 256 * 1024 * 1024;
const MAX_REQUESTS: u32 = 64 * 1024;
const MAX_READ: u32 = 256 * 1024;

async fn exchange(
    mut file: tokio::fs::File,
    size: u64,
    mut send: impl AsyncWrite + Unpin,
    mut receive: impl AsyncRead + Unpin,
    limit: u64,
) -> Result<Vec<u8>, Failure> {
    let read = |_: std::io::Error| Failure::Read;
    send.write_u64(size).await.map_err(read)?;
    let mut bytes_left = MAX_BYTES;
    let mut requests = MAX_REQUESTS;
    let mut data = Vec::new();
    loop {
        match receive.read_u8().await.map_err(read)? {
            b'R' => {
                let offset = receive.read_u64().await.map_err(read)?;
                let length = receive.read_u32().await.map_err(read)?;
                if !(1..=MAX_READ).contains(&length)
                    || u64::from(length) > size.saturating_sub(offset)
                {
                    return Err(Failure::Invalid);
                }
                bytes_left = bytes_left
                    .checked_sub(length.into())
                    .ok_or(Failure::TooLarge)?;
                requests = requests.checked_sub(1).ok_or(Failure::TooLarge)?;
                data.resize(length as usize, 0);
                file.seek(std::io::SeekFrom::Start(offset))
                    .await
                    .map_err(read)?;
                file.read_exact(&mut data).await.map_err(read)?;
                send.write_all(&data).await.map_err(read)?;
            }
            b'J' => {
                drop(send);
                let mut json = vec![];
                receive
                    .take(limit + 1)
                    .read_to_end(&mut json)
                    .await
                    .map_err(read)?;
                if json.len() as u64 > limit {
                    return Err(Failure::TooLarge);
                }
                return Ok(json);
            }
            _ => return Err(Failure::Invalid),
        }
    }
}

pub(crate) async fn report(
    program: &Path,
    path: &Path,
    budget: Duration,
) -> Result<Vec<u8>, Failure> {
    let mut command = Command::new(program);
    command.arg("probe-source");
    run(command, path, budget, MAX_REPORT).await
}

pub(crate) async fn run(
    mut command: Command,
    path: &Path,
    budget: Duration,
    limit: u64,
) -> Result<Vec<u8>, Failure> {
    if budget.is_zero() {
        return Err(Failure::TimedOut);
    }
    let task = async {
        // The scan already vetted a link inside the library: open what it leads to.
        let path = tokio::fs::canonicalize(path)
            .await
            .map_err(|_| Failure::Read)?;
        let file = tokio::fs::File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .await
            .map_err(|_| Failure::Read)?;
        let meta = file.metadata().await.map_err(|_| Failure::Read)?;
        if !meta.is_file() {
            return Err(Failure::Invalid);
        }
        let mut child = command
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| Failure::Unavailable)?;
        let send = child.stdin.take().ok_or(Failure::Read)?;
        let receive = child.stdout.take().ok_or(Failure::Read)?;
        let answer = exchange(file, meta.len(), send, receive, limit).await;
        if matches!(answer, Err(Failure::Invalid | Failure::TooLarge)) {
            return answer;
        }
        let status = child.wait().await.map_err(|_| Failure::Read)?;
        if !status.success() {
            return Err(Failure::from_code(status.code()));
        }
        answer
    };
    tokio::time::timeout(budget, task)
        .await
        .map_err(|_| Failure::TimedOut)?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(offset: u64, length: u32) -> Vec<u8> {
        [
            b"R".as_slice(),
            &offset.to_be_bytes(),
            &length.to_be_bytes(),
        ]
        .concat()
    }

    #[tokio::test]
    async fn only_requested_ranges_leave_the_host() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("private");
        std::fs::write(&path, b"abcd").unwrap();
        for (query, result) in [
            (request(1, 0), Err(Failure::Invalid)),
            (request(0, MAX_READ + 1), Err(Failure::Invalid)),
            (request(u64::MAX, 2), Err(Failure::Invalid)),
            (request(3, 2), Err(Failure::Invalid)),
            (b"J12345".to_vec(), Err(Failure::TooLarge)),
            (b"invalid".to_vec(), Err(Failure::Invalid)),
            (b"R".to_vec(), Err(Failure::Read)),
        ] {
            let file = tokio::fs::File::open(&path).await.unwrap();
            let mut sent = Vec::new();
            assert_eq!(
                exchange(file, 4, &mut sent, query.as_slice(), 4).await,
                result
            );
            assert_eq!(sent, 4u64.to_be_bytes());
        }
        let query = [request(2, 2), request(0, 1), b"J1234".to_vec()].concat();
        let mut sent = Vec::new();
        let file = tokio::fs::File::open(&path).await.unwrap();
        assert_eq!(
            exchange(file, 4, &mut sent, query.as_slice(), 4)
                .await
                .unwrap(),
            b"1234"
        );
        assert_eq!(sent, [4u64.to_be_bytes().as_slice(), b"cda"].concat());
    }
}
