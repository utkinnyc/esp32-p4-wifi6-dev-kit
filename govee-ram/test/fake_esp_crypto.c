// Host-only ESP-IDF stand-ins. Compile against the same headers as the P4.
#include <assert.h>
#include <string.h>
#include "aes/esp_aes.h"
#include "esp_random.h"
#include "mbedtls/aes.h"

void esp_fill_random(void *dst, size_t len)
{
    assert(len == 17);
    for (size_t i = 0; i < len; ++i) ((uint8_t *)dst)[i] = (uint8_t)i;
}

void esp_aes_init(esp_aes_context *ctx)
{
    memset(ctx, 0, sizeof(*ctx));
}

void esp_aes_free(esp_aes_context *ctx)
{
    memset(ctx, 0, sizeof(*ctx));
}

int esp_aes_setkey(esp_aes_context *ctx, const unsigned char *key, unsigned int bits)
{
    assert(bits == 128);
    ctx->key_bytes = bits / 8;
    memcpy(ctx->key, key, ctx->key_bytes);
    return 0;
}

int esp_aes_crypt_ecb(esp_aes_context *ctx, int mode, const unsigned char input[16],
                      unsigned char output[16])
{
    assert(ctx->key_bytes == 16 && input != output);
    assert(mode == ESP_AES_ENCRYPT || mode == ESP_AES_DECRYPT);
    mbedtls_aes_context aes;
    mbedtls_aes_init(&aes);
    int rc = mode == ESP_AES_ENCRYPT ? mbedtls_aes_setkey_enc(&aes, ctx->key, 128)
                                     : mbedtls_aes_setkey_dec(&aes, ctx->key, 128);
    if (rc == 0) rc = mbedtls_aes_crypt_ecb(&aes, mode, input, output);
    mbedtls_aes_free(&aes);
    return rc;
}
