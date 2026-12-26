#!/bin/sh
# Run with ESP-IDF v5.5.7 and bindgen-cli 0.73.2 when updating the P4 SDK.
set -eu
cd "$(dirname "$0")/.."
components="${IDF_PATH:?Source the ESP-IDF environment first}/components"
bindgen "$components/mbedtls/port/include/aes/esp_aes.h" \
    --use-core --rust-edition 2024 --rust-target 1.85 \
    --allowlist-function 'esp_(aes_(init|free|setkey|crypt_ecb)|fill_random)' \
    --allowlist-var 'ESP_AES_(ENCRYPT|DECRYPT)' --default-macro-constant-type signed \
    --allowlist-type esp_aes_context --no-derive-copy --no-derive-debug \
    --use-array-pointers-in-arguments --no-doc-comments --merge-extern-blocks \
    --output main/esp_crypto.rs -- \
    --target=riscv32-unknown-elf --sysroot="$(riscv32-esp-elf-gcc -print-sysroot)" \
    -I"$components/esp_common/include" -I"$components/hal/include" \
    -include "$components/esp_hw_support/include/esp_random.h"
