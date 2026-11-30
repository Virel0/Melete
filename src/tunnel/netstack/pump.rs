//! A connection's bytes, between its socket and the HTTP server, each way as far as the other
//! side has room.

use super::*;

/// Moves what's arrived to the HTTP server, and what it sent to the socket, as far as each
/// side has room.
pub(super) fn pump(socket: &mut tcp::Socket, ends: &mut Ends) {
    to_server(socket, ends);
    from_server(socket, ends);
}

fn to_server(socket: &mut tcp::Socket, ends: &mut Ends) {
    let Some(sender) = &ends.incoming else {
        return;
    };
    let mut server_gone = false;
    while socket.can_recv() {
        let permit = match sender.try_reserve() {
            Ok(permit) => permit,
            Err(TrySendError::Full(())) => return,
            Err(TrySendError::Closed(())) => {
                server_gone = true;
                break;
            }
        };
        let chunk = socket.recv(|buf| {
            let n = buf.len().min(CHUNK);
            (n, bytes::Bytes::copy_from_slice(&buf[..n]))
        });
        match chunk {
            Ok(chunk) if !chunk.is_empty() => permit.send(chunk),
            _ => break,
        }
    }
    // The peer has sent all it will: the server reads to the end.
    if server_gone || (!socket.may_recv() && !socket.can_recv()) {
        ends.incoming = None;
    }
}

/// Sends what the server wrote, and closes the socket for sending once it's done.
fn from_server(socket: &mut tcp::Socket, ends: &mut Ends) {
    while !ends.closed {
        let chunk = match ends.pending.take() {
            Some(chunk) => chunk,
            None => match ends.outgoing.try_recv() {
                Ok(chunk) => chunk,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => return finish(socket, ends),
            },
        };
        let sent = match socket.can_send() {
            true => socket.send_slice(&chunk).unwrap_or(0),
            false => 0,
        };
        if sent < chunk.len() {
            ends.pending = Some(chunk.slice(sent..));
            return;
        }
    }
}

/// The server's done with the connection: closed for sending, or dropped when it gave up on it
/// as idle, as what's unsent would hold it open.
fn finish(socket: &mut tcp::Socket, ends: &mut Ends) {
    if ends.timed_out.load(Ordering::SeqCst) {
        socket.abort();
    } else {
        socket.close();
    }
    ends.closed = true;
}
