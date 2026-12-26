// Host-only interface for the Python reference check.
#[path = "../main/codec.rs"]
mod codec;

use govee_h6076_core::{self as protocol, Frame, Reply, Session};

#[unsafe(no_mangle)]
pub extern "C" fn lamp_session(
    key_reply: &Frame,
    confirmation: &Frame,
    status: &Frame,
    on: bool,
    requests: &mut [Frame; 4],
    decoded: &mut Frame,
) -> bool {
    let mut session = Session::new(true);
    *decoded = [0; protocol::FRAME_LEN];
    for (i, reply) in [key_reply, confirmation].into_iter().enumerate() {
        let Some((plain, _)) = session.next_handshake(&codec::random()) else {
            return false;
        };
        requests[i] = plain;
        if session.encode(&mut requests[i], codec::aes) != Ok(true) {
            return false;
        }
        if session.receive(&plain, reply, codec::aes) != Ok(Some(Reply::Handshake)) {
            return false;
        }
    }
    let query = protocol::keep_alive();
    requests[2] = query;
    if session.encode(&mut requests[2], codec::aes) != Ok(true) {
        return false;
    }
    let Ok(Some(Reply::Command(frame))) = session.receive(&query, status, codec::aes) else {
        return false;
    };
    *decoded = frame;
    requests[3] = protocol::power(on);
    session.encode(&mut requests[3], codec::aes) == Ok(true)
}
