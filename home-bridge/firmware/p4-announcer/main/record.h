#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* Bridge record v1 (home-bridge/contracts/bridge-record.schema.json).
 * Plain C + cJSON only, so it also builds on the host for tests. */

typedef struct {
    char *key;
    char *value;
} record_txt_t;

typedef struct {
    char *instance_name;
    char *hostname;
    uint8_t (*addresses)[4];
    size_t n_addresses;
    uint16_t port;
    record_txt_t *txt;
    size_t n_txt;
} record_t;

/* Parses and validates json. Returns true and fills *out on success; out must be
 * released with record_free. On failure *out is zeroed and err (if non-NULL)
 * holds the reasons, separated by "; ". */
bool record_parse(const char *json, size_t len, record_t *out, char *err, size_t err_len);

void record_free(record_t *r);

/* TXT entries compare as a key/value set; addresses compare in order. */
bool record_equal(const record_t *a, const record_t *b);
