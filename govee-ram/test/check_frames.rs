// Host-only interface for the Python reference check.
#[path = "../main/codec.rs"]
mod codec;

use govee_h6076_core::{self as protocol, Frame, Key, PRE_SHARED_KEY};

#[unsafe(no_mangle)]
pub extern "C" fn lamp_handshake(step: u8, wire: &mut Frame) -> bool {
    let Some(plain) = codec::handshake(step) else {
        return false;
    };
    *wire = codec::encode(&PRE_SHARED_KEY, &plain).unwrap();
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn lamp_query(key: &Key, wire: &mut Frame) {
    *wire = codec::encode(key, &protocol::keep_alive()).unwrap();
}

#[unsafe(no_mangle)]
pub extern "C" fn lamp_power(key: &Key, on: bool, wire: &mut Frame) {
    *wire = codec::encode(key, &protocol::power(on)).unwrap();
}

#[unsafe(no_mangle)]
pub extern "C" fn lamp_decode(key: &Key, wire: &Frame, plain: &mut Frame) -> bool {
    codec::decode(key, wire, plain)
}
