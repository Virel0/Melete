//! A single open file for the lifetime of a probe. Give the command
//! its size and the bytes it requests. Keep the path and environment here.

use super::*;
use crate::media_source::{self, MAX_READ, MediaSource};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub(crate) mod hls;
pub(crate) mod library_text;
mod staged;

// A long MP4's index is read several times over, and a fragmented one takes about three
// requests a fragment, so a film can need far more than its headers. The deadline bounds a probe
// long before these do on ordinary files.
const MAX_BYTES: u64 = 256 * 1024 * 1024;
const MAX_REQUESTS: u32 = 64 * 1024;

pub(crate) async fn exchange(
    file: &dyn MediaSource,
    send: impl AsyncWrite + Unpin,
    receive: impl AsyncRead + Unpin,
    limit: u64,
) -> Result<Vec<u8>, Failure> {
    exchange_part(file, send, receive, limit, &mut Budget::default())
        .await?
        .ok_or(Failure::Read)
}

/// A second encoder attempt must not get a second allocation of remote reads.
#[derive(Default)]
pub(crate) struct Budget {
    bytes: u64,
    requests: u32,
}

/// Only an EOF between complete messages may be an unsupported conversion.
/// The caller must also require an explicit refusal from the child process.
pub(crate) async fn exchange_part(
    file: &dyn MediaSource,
    mut send: impl AsyncWrite + Unpin,
    mut receive: impl AsyncRead + Unpin,
    limit: u64,
    budget: &mut Budget,
) -> Result<Option<Vec<u8>>, Failure> {
    let read = |_: std::io::Error| Failure::Read;
    let size = file.size();
    send.write_u64(size).await.map_err(read)?;
    loop {
        let mut command = [0];
        if receive.read(&mut command).await.map_err(read)? == 0 {
            return Ok(None);
        }
        match command[0] {
            b'R' => {
                let offset = receive.read_u64().await.map_err(read)?;
                let length = receive.read_u32().await.map_err(read)?;
                if !(1..=MAX_READ as u32).contains(&length)
                    || u64::from(length) > size.saturating_sub(offset)
                {
                    return Err(Failure::Invalid);
                }
                if budget.bytes + u64::from(length) > MAX_BYTES || budget.requests >= MAX_REQUESTS {
                    return Err(Failure::TooLarge);
                }
                budget.bytes += u64::from(length);
                budget.requests += 1;
                let data = file.read_at(offset, length as usize).await.map_err(read)?;
                if data.len() != length as usize {
                    return Err(Failure::Read);
                }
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
                return Ok(Some(json));
            }
            _ => return Err(Failure::Invalid),
        }
    }
}

/// Unlike a vetted library link, a temporary part must itself be a
/// regular file. Keep its descriptor for the entire probe.
pub(super) async fn staged_report(program: &Path, path: &Path) -> Result<(Vec<u8>, u64), Failure> {
    let task = async {
        let file = media_source::local(path).await.map_err(|_| Failure::Read)?;
        let mut command = Command::new(program);
        command.arg("probe-source");
        let bytes = invoke(command, file.as_ref(), MAX_REPORT).await?;
        staged::check(file.as_ref()).await?;
        Ok((bytes, file.size()))
    };
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .map_err(|_| Failure::TimedOut)?
}

pub(crate) async fn report(
    program: &Path,
    path: &Path,
    budget: Duration,
) -> Result<Vec<u8>, Failure> {
    measured_report(program, path, budget)
        .await
        .map(|(data, _)| data)
}

/// Pair the report with the exact length seen by the helper. The path may
/// have been replaced by the time the host converts the sample clock.
pub(super) async fn measured_report(
    program: &Path,
    path: &Path,
    budget: Duration,
) -> Result<(Vec<u8>, u64), Failure> {
    let mut command = Command::new(program);
    command.arg("probe-source");
    measured(command, path, budget, MAX_REPORT).await
}

pub(crate) async fn run(
    command: Command,
    path: &Path,
    budget: Duration,
    limit: u64,
) -> Result<Vec<u8>, Failure> {
    measured(command, path, budget, limit)
        .await
        .map(|(data, _)| data)
}

async fn measured(
    command: Command,
    path: &Path,
    budget: Duration,
    limit: u64,
) -> Result<(Vec<u8>, u64), Failure> {
    if budget.is_zero() {
        return Err(Failure::TimedOut);
    }
    let task = async {
        // The scan already vetted a link inside the library: open what it leads to.
        let path = tokio::fs::canonicalize(path)
            .await
            .map_err(|_| Failure::Read)?;
        let file = media_source::local(&path)
            .await
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::InvalidInput => Failure::Invalid,
                _ => Failure::Read,
            })?;
        let data = invoke(command, file.as_ref(), limit).await?;
        Ok((data, file.size()))
    };
    tokio::time::timeout(budget, task)
        .await
        .map_err(|_| Failure::TimedOut)?
}

/// Run a source command on an already open reader. The caller supplies the
/// deadline, which may cover several commands on the same file.
pub(crate) async fn invoke(
    mut command: Command,
    file: &dyn MediaSource,
    limit: u64,
) -> Result<Vec<u8>, Failure> {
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
    let answer = exchange(file, send, receive, limit).await;
    if matches!(answer, Err(Failure::Invalid | Failure::TooLarge)) {
        return answer;
    }
    let status = child.wait().await.map_err(|_| Failure::Read)?;
    if !status.success() {
        return Err(Failure::from_code(status.code()));
    }
    answer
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
    async fn only_a_clean_stop_can_share_the_rest_of_the_read_budget() {
        let file = WrongLength(1);
        let first = request(0, 1);
        for mut budget in [
            Budget {
                bytes: MAX_BYTES - 1,
                requests: 0,
            },
            Budget {
                bytes: 0,
                requests: MAX_REQUESTS - 1,
            },
        ] {
            assert_eq!(
                exchange_part(&file, Vec::new(), first.as_slice(), 4, &mut budget).await,
                Ok(None)
            );
            assert_eq!(
                exchange_part(&file, Vec::new(), first.as_slice(), 4, &mut budget).await,
                Err(Failure::TooLarge)
            );
        }
        for bad in [b"R".as_slice(), b"R123456789", b"?", b"J12345"] {
            assert!(
                exchange_part(&file, Vec::new(), bad, 4, &mut Budget::default())
                    .await
                    .is_err()
            );
        }
        assert_eq!(
            exchange(&file, Vec::new(), first.as_slice(), 4).await,
            Err(Failure::Read)
        );
    }

    #[tokio::test]
    async fn only_requested_ranges_leave_the_host() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("private");
        std::fs::write(&path, b"abcd").unwrap();
        let file = media_source::local(&path).await.unwrap();
        for (query, result) in [
            (request(1, 0), Err(Failure::Invalid)),
            (request(0, MAX_READ as u32 + 1), Err(Failure::Invalid)),
            (request(u64::MAX, 2), Err(Failure::Invalid)),
            (request(3, 2), Err(Failure::Invalid)),
            (b"J12345".to_vec(), Err(Failure::TooLarge)),
            (b"invalid".to_vec(), Err(Failure::Invalid)),
            (b"R".to_vec(), Err(Failure::Read)),
        ] {
            let mut sent = Vec::new();
            assert_eq!(
                exchange(file.as_ref(), &mut sent, query.as_slice(), 4).await,
                result
            );
            assert_eq!(sent, 4u64.to_be_bytes());
        }
        let query = [request(2, 2), request(0, 1), b"J1234".to_vec()].concat();
        let mut sent = Vec::new();
        assert_eq!(
            exchange(file.as_ref(), &mut sent, query.as_slice(), 4)
                .await
                .unwrap(),
            b"1234"
        );
        assert_eq!(sent, [4u64.to_be_bytes().as_slice(), b"cda"].concat());
    }

    // A faulty remote source could hand us part of the request or a whole
    // cache block. Never forward either result to a child process.
    struct WrongLength(usize);

    impl MediaSource for WrongLength {
        fn size(&self) -> u64 {
            4
        }

        fn read_at(
            &self,
            _: u64,
            _: usize,
        ) -> futures_util::future::BoxFuture<'_, std::io::Result<Vec<u8>>> {
            Box::pin(async move { Ok(vec![0; self.0]) })
        }
    }

    #[tokio::test]
    async fn a_short_or_extra_response_never_reaches_the_command() {
        let query = [request(1, 2), b"J1234".to_vec()].concat();
        for wrong in [1, 3] {
            let mut sent = Vec::new();
            assert_eq!(
                exchange(&WrongLength(wrong), &mut sent, query.as_slice(), 4).await,
                Err(Failure::Read)
            );
            assert_eq!(sent, 4u64.to_be_bytes());
        }
    }
}
