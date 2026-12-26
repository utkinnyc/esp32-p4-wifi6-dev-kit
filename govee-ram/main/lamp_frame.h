#pragma once

#include <stdbool.h>
#include <stdint.h>

extern const uint8_t lamp_initial_key[16];

bool lamp_handshake(uint8_t step, uint8_t wire[20]);
bool lamp_query(const uint8_t key[16], uint8_t wire[20]);
bool lamp_power(const uint8_t key[16], bool on, uint8_t wire[20]);
bool lamp_decode(const uint8_t key[16], const uint8_t wire[20], uint8_t plain[20]);
