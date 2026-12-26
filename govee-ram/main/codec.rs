use core::mem::MaybeUninit;
use govee_h6076_core::Key;

#[path = "esp_crypto.rs"]
mod ffi;

pub fn random() -> [u8; 17] {
    let mut random = [0u8; 17];
    // SAFETY: ESP-IDF fills exactly len bytes and does not retain the buffer.
    unsafe { ffi::esp_fill_random(random.as_mut_ptr().cast(), random.len()) };
    random
}

pub fn aes(key: &Key, encrypt: bool, block: &mut Key) -> Result<(), ()> {
    let mode = if encrypt {
        ffi::ESP_AES_ENCRYPT
    } else {
        ffi::ESP_AES_DECRYPT
    };
    let input = *block;
    let mut ctx = MaybeUninit::<ffi::esp_aes_context>::uninit();
    let ctx = ctx.as_mut_ptr();
    // SAFETY: IDF initializes the context before use and clears it on both
    // success and failure. The key and disjoint blocks live through each call.
    unsafe {
        ffi::esp_aes_init(ctx);
        let ok = ffi::esp_aes_setkey(ctx, key.as_ptr(), 128) == 0
            && ffi::esp_aes_crypt_ecb(ctx, mode, &input, block) == 0;
        ffi::esp_aes_free(ctx);
        ok.then_some(()).ok_or(())
    }
}
