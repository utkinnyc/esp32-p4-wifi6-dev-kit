#include "lamp_frame.h"

#include "esp_random.h"
#include "mbedtls/aes.h"
#include "mbedtls/platform_util.h"

// H6076 protocol constant from govee_h6076.protocol, used only for the handshake.
const uint8_t lamp_initial_key[16] = {
    'M', 'a', 'k', 'i', 'n', 'g', 'L', 'i', 'f', 'e', 'S', 'm', 'a', 'r', 't', 'e'
};

static uint8_t checksum(const uint8_t frame[20])
{
    uint8_t sum = 0;
    for (int i = 0; i < 19; ++i) {
        sum ^= frame[i];
    }
    return sum;
}

static void swap(uint8_t *a, uint8_t *b)
{
    uint8_t tmp = *a;
    *a = *b;
    *b = tmp;
}

// The lamp restarts RC4 on each frame for the four bytes after the AES block.
static void transform_tail(const uint8_t key[16], const uint8_t input[4], uint8_t output[4])
{
    uint8_t s[256];
    for (int i = 0; i < 256; ++i) {
        s[i] = (uint8_t)i;
    }
    uint8_t j = 0;
    for (int i = 0; i < 256; ++i) {
        j = (uint8_t)(j + s[i] + key[i % 16]);
        swap(&s[i], &s[j]);
    }
    j = 0;
    for (int i = 1; i <= 4; ++i) {
        j = (uint8_t)(j + s[i]);
        swap(&s[i], &s[j]);
        output[i - 1] = input[i - 1] ^ s[(uint8_t)(s[i] + s[j])];
    }
    mbedtls_platform_zeroize(s, sizeof(s));
}

static bool transform(const uint8_t key[16], int mode, const uint8_t input[20], uint8_t output[20])
{
    mbedtls_aes_context aes;
    mbedtls_aes_init(&aes);
    int rc = mode == MBEDTLS_AES_ENCRYPT ? mbedtls_aes_setkey_enc(&aes, key, 128)
                                         : mbedtls_aes_setkey_dec(&aes, key, 128);
    if (rc == 0) {
        rc = mbedtls_aes_crypt_ecb(&aes, mode, input, output);
    }
    mbedtls_aes_free(&aes);
    if (rc != 0) {
        return false;
    }
    transform_tail(key, input + 16, output + 16);
    return true;
}

static bool encode(const uint8_t key[16], uint8_t plain[20], uint8_t wire[20])
{
    plain[19] = checksum(plain);
    return transform(key, MBEDTLS_AES_ENCRYPT, plain, wire);
}

bool lamp_handshake(uint8_t step, uint8_t wire[20])
{
    if (step != 1 && step != 2) {
        return false;
    }
    uint8_t plain[20] = {0xe7, step};
    esp_fill_random(plain + 2, 17);
    return encode(lamp_initial_key, plain, wire);
}

bool lamp_query(const uint8_t key[16], uint8_t wire[20])
{
    uint8_t plain[20] = {0xaa, 0x01};
    return encode(key, plain, wire);
}

bool lamp_power(const uint8_t key[16], bool on, uint8_t wire[20])
{
    uint8_t plain[20] = {0x33, 0x01, on};
    return encode(key, plain, wire);
}

bool lamp_decode(const uint8_t key[16], const uint8_t wire[20], uint8_t plain[20])
{
    if (!transform(key, MBEDTLS_AES_DECRYPT, wire, plain) || checksum(plain) != plain[19]) {
        mbedtls_platform_zeroize(plain, 20);
        return false;
    }
    return true;
}
