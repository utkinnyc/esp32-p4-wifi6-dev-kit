#pragma once

#include <stdbool.h>
#include <stdint.h>

// Rust application entry point called by ESP-IDF's app_main.
uint32_t run_lamps(uint32_t count, bool check_command);

// Blocking NimBLE operations called from Rust on the main task.
bool ble_start_scan(void);
bool ble_found(uint32_t index);
bool ble_open(uint32_t index);
bool ble_can_retry(void);
bool ble_subscribe(void);
bool ble_send(const uint8_t frame[20]);
bool ble_recv(uint8_t frame[20], uint32_t timeout_ms);
bool ble_close(void);
uint32_t probe_time_ms(void);
void report_power(uint32_t index, bool on);
void report_result(uint32_t index, bool ok);
