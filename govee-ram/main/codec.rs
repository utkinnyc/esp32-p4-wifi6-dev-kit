use govee_h6076_core::Key;

unsafe extern "C" {
    fn lamp_random(bytes: *mut [u8; 17]);
    fn lamp_aes(key: *const Key, encrypt: bool, input: *const u8, output: *mut u8) -> bool;
}

pub fn random() -> [u8; 17] {
    let mut random = [0; 17];
    // SAFETY: lamp_random fills exactly 17 bytes synchronously.
    unsafe { lamp_random(&mut random) };
    random
}

pub fn aes(key: &Key, encrypt: bool, block: &mut Key) -> Result<(), ()> {
    let input = *block;
    // SAFETY: AES accesses only the disjoint 16-byte buffers during this call.
    unsafe { lamp_aes(key, encrypt, input.as_ptr(), block.as_mut_ptr()) }
        .then_some(())
        .ok_or(())
}
