use govee_h6076_core::{self as protocol, Frame, Key};

unsafe extern "C" {
    fn lamp_random(bytes: *mut [u8; 17]);
    fn lamp_aes(key: *const Key, encrypt: bool, input: *const u8, output: *mut u8) -> bool;
}

pub fn handshake(step: u8) -> Option<Frame> {
    if !matches!(step, 1 | 2) {
        return None;
    }
    let mut random = [0; 17];
    // SAFETY: lamp_random fills exactly 17 bytes synchronously.
    unsafe { lamp_random(&mut random) };
    Some(protocol::handshake(step, &random))
}

fn transform(key: &Key, encrypt: bool, input: &Frame, output: &mut Frame) -> bool {
    // SAFETY: AES only accesses the first 16 bytes of disjoint 20-byte buffers.
    if !unsafe { lamp_aes(key, encrypt, input.as_ptr(), output.as_mut_ptr()) } {
        return false;
    }
    output[16..].copy_from_slice(&input[16..]);
    protocol::transform_tail(key, &mut output[16..]);
    true
}

pub fn encode(key: &Key, plain: &Frame) -> Option<Frame> {
    let mut wire = [0; protocol::FRAME_LEN];
    transform(key, true, plain, &mut wire).then_some(wire)
}

pub fn decode(key: &Key, wire: &Frame, plain: &mut Frame) -> bool {
    if transform(key, false, wire, plain) && protocol::valid(plain) {
        return true;
    }
    for byte in plain {
        // SAFETY: erase the rejected plaintext even when the caller discards it.
        unsafe { core::ptr::write_volatile(byte, 0) };
    }
    false
}
