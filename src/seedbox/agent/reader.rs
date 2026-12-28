//! A missing piece can be reported without transferring a full unverified block.
use super::*;
use tokio::sync::Mutex;

const HELLO: &[u8] = b"MSBA\x03";

#[derive(Default)]
enum State {
    #[default]
    New,
    Open(Box<Stream>),
    Disabled,
}

/// At most one remote file descriptor per active selection.
#[derive(Default)]
pub(crate) struct Reader(Mutex<State>);

async fn open(connection: &Connection, path: &str, size: u64) -> io::Result<Box<Stream>> {
    let plan = connection.agent.as_ref().ok_or_else(invalid)?;
    let folder = &plan.target.folder;
    let file = path
        .strip_prefix(folder)
        .and_then(|rest| rest.strip_prefix('/'))
        .filter(|p| safe(p))
        .ok_or_else(invalid)?;
    let mut stream = channel(connection, include_str!("read.sh")).await?;
    stream.write_all(plan.target.sha256.as_bytes()).await?;
    stream.write_all(b"\n").await?;
    stream.write_all(HELLO).await?;
    for value in [folder.as_str(), file] {
        stream.write_u16(value.len() as u16).await?;
        stream.write_all(value.as_bytes()).await?;
    }
    stream.write_u64(size).await?;
    stream.flush().await?;
    let mut reply = [0; 5];
    stream.read_exact(&mut reply).await?;
    if reply != HELLO {
        return Err(invalid());
    }
    Ok(Box::new(stream))
}

async fn piece(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    offset: u64,
    expected: &[u8],
    buf: &mut [u8],
) -> io::Result<bool> {
    stream.write_u64(offset).await?;
    stream.write_u32(buf.len() as u32).await?;
    stream.write_all(expected).await?;
    stream.flush().await?;
    match stream.read_u32().await? as usize {
        0 => Ok(false),
        n if n == buf.len() => {
            stream.read_exact(buf).await?;
            Ok(true)
        }
        _ => Err(invalid()),
    }
}

impl Reader {
    /// None means continue via the already open SFTP handle. Never accept
    /// a helper's success as evidence that the bytes match the manifest.
    pub(crate) async fn read(
        &self,
        connection: &Connection,
        path: &str,
        size: u64,
        offset: u64,
        expected: &[u8],
        buf: &mut [u8],
    ) -> Option<bool> {
        let mut state = self.0.lock().await;
        // Cancellation or a malformed frame must never carry bytes into a new request.
        let mut stream = match std::mem::replace(&mut *state, State::Disabled) {
            State::New => timeout(Duration::from_secs(3), open(connection, path, size))
                .await
                .ok()?
                .ok()?,
            State::Open(s) => s,
            State::Disabled => return None,
        };
        let result = timeout(
            Duration::from_secs(8),
            piece(&mut stream, offset, expected, buf),
        )
        .await
        .ok()?
        .ok()?;
        *state = State::Open(stream);
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn missing_short_or_oversized_responses_never_count_as_pieces() {
        for length in [0u32, 1, 2, 3, u32::MAX] {
            let (mut melete, mut remote) = tokio::io::duplex(128);
            remote.write_u32(length).await.unwrap();
            remote.write_all(b"ab").await.unwrap();
            remote.shutdown().await.unwrap();
            let mut bytes = [0; 2];
            let reply = piece(&mut melete, 23, &[7; 20], &mut bytes).await;
            assert_eq!(
                reply.ok(),
                match length {
                    0 => Some(false),
                    2 => Some(true),
                    _ => None,
                }
            );
            assert_eq!(remote.read_u64().await.unwrap(), 23);
            assert_eq!(remote.read_u32().await.unwrap(), 2);
            let mut digest = [0; 20];
            remote.read_exact(&mut digest).await.unwrap();
            assert_eq!(digest, [7; 20]);
        }
    }
}
