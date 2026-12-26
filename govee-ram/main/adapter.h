#pragma once

#include <stdbool.h>
#include <stdint.h>

uint32_t run_lamps(uint32_t count, bool continuous, bool check_command);

bool ble_scan(bool initial);
bool ble_found(uint32_t index);
bool ble_connected(uint32_t index);
// Zero means connected, one means controller full, negative means failed.
int32_t ble_open(uint32_t index);
bool ble_subscribe(uint32_t index);
bool ble_send(uint32_t index, const uint8_t frame[20]);
bool ble_recv(uint32_t index, uint8_t frame[20], uint32_t timeout_ms);
bool ble_close(uint32_t index);
uint32_t probe_time_ms(void);
void pause_ms(uint32_t ms);
void report_power(uint32_t index, bool on);
void report_round(uint32_t reads, uint32_t connected, uint32_t total);
