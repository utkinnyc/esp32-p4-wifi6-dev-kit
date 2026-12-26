"""Compare the RAM probe's packet codec with the installed govee_h6076 library."""

import ctypes as c
import os
import subprocess
import tempfile
from pathlib import Path

from govee_h6076 import protocol


def build(tmp):
    main = Path(__file__).resolve().parents[1] / 'main'
    tls = Path(os.environ['IDF_PATH']) / 'components/mbedtls/mbedtls'
    (tmp / 'config.h').write_text('#define MBEDTLS_AES_C\n')
    # Use repeatable filler to verify the exact bytes in each handshake.
    (tmp / 'esp_random.h').write_text('''
#include <stddef.h>
static inline void esp_fill_random(void *dst, size_t len) {
    for (size_t i = 0; i < len; ++i) ((unsigned char *)dst)[i] = (unsigned char)i;
}
''')
    library = tmp / 'frames.so'
    objects = []
    for source in [main / 'lamp_frame.c', tls / 'library/aes.c', tls / 'library/platform_util.c']:
        obj = tmp / source.with_suffix('.o').name
        subprocess.run([
            'cc', '-std=c11', '-Wall', '-Wextra', '-Werror', '-fPIC', '-c',
            '-DMBEDTLS_CONFIG_FILE="config.h"', '-I', tmp, '-I', tls / 'include', source, '-o', obj,
        ], check=True)
        objects.append(f'-Clink-arg={obj}')
    core = tmp / 'libgovee_h6076_core.rlib'
    rustc = ['rustc', '--edition=2024', '-Dwarnings']
    subprocess.run([
        *rustc, '--crate-type=rlib', '--crate-name=govee_h6076_core',
        main.parent / 'vendor/govee-h6076-core/src/lib.rs', '-o', core,
    ], check=True)
    subprocess.run([
        *rustc, '--crate-type=cdylib', '--extern', f'govee_h6076_core={core}',
        Path(__file__).with_suffix('.rs'), *objects, '-o', library,
    ], check=True)
    return c.CDLL(str(library))


def check(lib):
    buf = c.POINTER(c.c_ubyte)
    lib.lamp_session.argtypes = [c.c_char_p, c.c_char_p, c.c_char_p, c.c_bool, buf, buf]
    lib.lamp_session.restype = c.c_bool
    requests = (c.c_ubyte * 80)()
    decoded = (c.c_ubyte * 20)()
    initial = protocol.FrameCipher(protocol.PRE_SHARED_KEY)
    handshake = b"".join(initial.encrypt(protocol.frame(0xe7, step, *range(17))) for step in (1, 2))
    confirm = initial.encrypt(protocol.frame(0xe7, 2))

    for key in (bytes(16), bytes(range(16)), bytes(reversed(range(16))), os.urandom(16)):
        key_reply = initial.encrypt(protocol.frame(0xe7, 1, *key))
        cipher = protocol.FrameCipher(key)
        for on in (False, True):
            status = protocol.frame(0xaa, 1, int(on))
            packet = cipher.encrypt(status)
            assert lib.lamp_session(key_reply, confirm, packet, on, requests, decoded)
            assert bytes(decoded) == status
            assert bytes(requests) == (handshake + cipher.encrypt(protocol.keep_alive())
                                      + cipher.encrypt(protocol.power(on)))
            corrupt = packet[:-1] + bytes([packet[-1] ^ 1])
            unrelated = cipher.encrypt(protocol.power(on))
            for invalid in (corrupt, unrelated):
                assert not lib.lamp_session(key_reply, confirm, invalid, on, requests, decoded)
                assert bytes(decoded) == bytes(20)
            assert not lib.lamp_session(confirm, key_reply, packet, on, requests, decoded)
    print('H6076 session, query, power, wrong replies and invalid checksum: OK')


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as d:
        check(build(Path(d)))
