#include "lamp_frame.h"

#include "esp_random.h"
#include "mbedtls/aes.h"

void lamp_random(uint8_t bytes[17])
{
    esp_fill_random(bytes, 17);
}

bool lamp_aes(const uint8_t key[16], bool encrypt, const uint8_t input[16], uint8_t output[16])
{
    mbedtls_aes_context aes;
    mbedtls_aes_init(&aes);
    int rc = encrypt ? mbedtls_aes_setkey_enc(&aes, key, 128)
                     : mbedtls_aes_setkey_dec(&aes, key, 128);
    if (rc == 0) {
        rc = mbedtls_aes_crypt_ecb(&aes, encrypt ? MBEDTLS_AES_ENCRYPT : MBEDTLS_AES_DECRYPT,
                                   input, output);
    }
    mbedtls_aes_free(&aes);
    return rc == 0;
}
