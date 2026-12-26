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
    for fn, args in [
        (lib.lamp_handshake, [c.c_uint8, buf]),
        (lib.lamp_query, [c.c_char_p, buf]),
        (lib.lamp_power, [c.c_char_p, c.c_bool, buf]),
        (lib.lamp_decode, [c.c_char_p, c.c_char_p, buf]),
    ]:
        fn.argtypes = args
        fn.restype = c.c_bool if fn in (lib.lamp_decode, lib.lamp_handshake) else None
    wire = (c.c_ubyte * 20)()
    plain = (c.c_ubyte * 20)()
    initial = protocol.FrameCipher(protocol.PRE_SHARED_KEY)
    for step in (1, 2):
        assert lib.lamp_handshake(step, wire)
        assert initial.decrypt(bytes(wire)) == protocol.frame(0xe7, step, *range(17))
    assert not lib.lamp_handshake(3, wire)

    for key in (bytes(16), bytes(range(16)), bytes(reversed(range(16))), os.urandom(16)):
        reply = protocol.frame(0xe7, 1, *key)
        assert lib.lamp_decode(protocol.PRE_SHARED_KEY, initial.encrypt(reply), plain)
        assert bytes(plain) == reply
        cipher = protocol.FrameCipher(key)
        lib.lamp_query(key, wire)
        assert bytes(wire) == cipher.encrypt(protocol.keep_alive())
        for on in (False, True):
            lib.lamp_power(key, on, wire)
            assert bytes(wire) == cipher.encrypt(protocol.power(on))
            status = protocol.frame(0xaa, 1, int(on))
            packet = cipher.encrypt(status)
            assert lib.lamp_decode(key, packet, plain)
            assert bytes(plain) == status
            corrupt = packet[:-1] + bytes([packet[-1] ^ 1])
            assert not lib.lamp_decode(key, corrupt, plain)
            assert bytes(plain) == bytes(20)
    print('H6076 handshake, query, power, replies and invalid checksum: OK')


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as d:
        check(build(Path(d)))
