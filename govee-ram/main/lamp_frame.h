#pragma once

#include <stdbool.h>
#include <stdint.h>

void lamp_random(uint8_t bytes[17]);
bool lamp_aes(const uint8_t key[16], bool encrypt, const uint8_t input[16], uint8_t output[16]);
