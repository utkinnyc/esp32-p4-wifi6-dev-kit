#include "record.h"

#include <math.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "cJSON.h"

/* Rules mirror home-bridge/contracts/validate_record.py. */

static const char *const TOP_KEYS[] = {
    "schema_version", "instance_name", "hostname", "addresses", "port", "txt",
};
#define N_TOP_KEYS (sizeof(TOP_KEYS) / sizeof(TOP_KEYS[0]))

typedef struct {
    char *buf;
    size_t len;
    size_t used;
    int count;
} errbuf_t;

static void add_err(errbuf_t *e, const char *fmt, ...)
{
    e->count++;
    if (!e->buf || e->len == 0) {
        return;
    }
    if (e->used > 0 && e->used + 2 < e->len) {
        memcpy(e->buf + e->used, "; ", 3);
        e->used += 2;
    }
    if (e->used + 1 >= e->len) {
        return;
    }
    va_list ap;
    va_start(ap, fmt);
    int n = vsnprintf(e->buf + e->used, e->len - e->used, fmt, ap);
    va_end(ap);
    if (n > 0) {
        e->used += (size_t)n < e->len - e->used ? (size_t)n : e->len - e->used - 1;
    }
}

static bool is_digit(char c) { return c >= '0' && c <= '9'; }
static bool is_upper_hex(char c) { return is_digit(c) || (c >= 'A' && c <= 'F'); }
static bool is_alnum(char c) { return is_digit(c) || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z'); }

static bool all_digits(const char *s)
{
    if (!*s) {
        return false;
    }
    for (; *s; s++) {
        if (!is_digit(*s)) {
            return false;
        }
    }
    return true;
}

/* ^[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?$ */
static bool is_dns_label(const char *s)
{
    size_t n = strlen(s);
    if (n < 1 || n > 63 || !is_alnum(s[0]) || !is_alnum(s[n - 1])) {
        return false;
    }
    for (size_t i = 1; i + 1 < n; i++) {
        if (!is_alnum(s[i]) && s[i] != '-') {
            return false;
        }
    }
    return true;
}

static size_t utf8_codepoints(const char *s)
{
    size_t n = 0;
    for (; *s; s++) {
        if (((unsigned char)*s & 0xC0) != 0x80) {
            n++;
        }
    }
    return n;
}

/* Same acceptance as Python's ipaddress.IPv4Address(str): four decimal octets,
 * 1-3 ASCII digits each, no leading zeros, each <= 255. */
static bool parse_ipv4(const char *s, uint8_t out[4])
{
    for (int i = 0; i < 4; i++) {
        size_t n = 0;
        unsigned v = 0;
        while (is_digit(s[n])) {
            v = v * 10 + (unsigned)(s[n] - '0');
            if (++n > 3) {
                return false;
            }
        }
        if (n == 0 || (n > 1 && s[0] == '0') || v > 255) {
            return false;
        }
        out[i] = (uint8_t)v;
        s += n;
        if (i < 3) {
            if (*s != '.') {
                return false;
            }
            s++;
        }
    }
    return *s == '\0';
}

static bool txt_c_num(const char *s) { return s[0] >= '1' && s[0] <= '9' && (s[1] == '\0' || all_digits(s + 1)); }

static bool txt_id(const char *s)
{
    if (strlen(s) != 17) {
        return false;
    }
    for (int i = 0; i < 17; i++) {
        if (i % 3 == 2 ? s[i] != ':' : !is_upper_hex(s[i])) {
            return false;
        }
    }
    return true;
}

/* Python's ^.+$: non-empty, no newline. */
static bool txt_md(const char *s) { return *s && !strchr(s, '\n'); }

static bool txt_pv(const char *s)
{
    const char *dot = strchr(s, '.');
    if (!dot || dot == s || !dot[1]) {
        return false;
    }
    for (const char *p = s; p < dot; p++) {
        if (!is_digit(*p)) {
            return false;
        }
    }
    return all_digits(dot + 1);
}

static bool txt_sf(const char *s) { return (s[0] == '0' || s[0] == '1') && s[1] == '\0'; }

static bool txt_sh(const char *s)
{
    if (strlen(s) != 8 || s[6] != '=' || s[7] != '=') {
        return false;
    }
    for (int i = 0; i < 6; i++) {
        if (!is_alnum(s[i]) && s[i] != '+' && s[i] != '/') {
            return false;
        }
    }
    return true;
}

static const struct {
    const char *key;
    bool (*valid)(const char *);
} TXT_RULES[] = {
    {"c#", txt_c_num}, {"ff", all_digits}, {"id", txt_id}, {"md", txt_md}, {"pv", txt_pv},
    {"s#", all_digits}, {"sf", txt_sf}, {"ci", all_digits}, {"sh", txt_sh},
};
#define N_TXT_RULES (sizeof(TXT_RULES) / sizeof(TXT_RULES[0]))

/* cJSON keeps duplicate keys and returns the first on lookup; Python keeps the last.
 * Reject duplicates so the two cannot disagree. */
static bool has_duplicate_keys(const cJSON *obj, const char **dup)
{
    for (const cJSON *a = obj->child; a; a = a->next) {
        for (const cJSON *b = a->next; b; b = b->next) {
            if (strcmp(a->string, b->string) == 0) {
                *dup = a->string;
                return true;
            }
        }
    }
    return false;
}

static void validate(const cJSON *root, errbuf_t *e)
{
    if (!cJSON_IsObject(root)) {
        add_err(e, "record must be an object");
        return;
    }
    const char *dup;
    if (has_duplicate_keys(root, &dup)) {
        add_err(e, "duplicate key: %s", dup);
    }

    bool missing = false;
    for (size_t i = 0; i < N_TOP_KEYS; i++) {
        if (!cJSON_GetObjectItemCaseSensitive(root, TOP_KEYS[i])) {
            add_err(e, "missing key: %s", TOP_KEYS[i]);
            missing = true;
        }
    }
    for (const cJSON *it = root->child; it; it = it->next) {
        bool known = false;
        for (size_t i = 0; i < N_TOP_KEYS; i++) {
            known |= strcmp(it->string, TOP_KEYS[i]) == 0;
        }
        if (!known) {
            add_err(e, "unknown key: %s", it->string);
        }
    }
    if (missing) {
        return;
    }

    const cJSON *ver = cJSON_GetObjectItemCaseSensitive(root, "schema_version");
    if (!cJSON_IsNumber(ver) || ver->valuedouble != 1.0) {
        add_err(e, "schema_version must be 1");
    }

    const cJSON *name = cJSON_GetObjectItemCaseSensitive(root, "instance_name");
    size_t name_len = cJSON_IsString(name) ? utf8_codepoints(name->valuestring) : 0;
    if (name_len < 1 || name_len > 63) {
        add_err(e, "instance_name must be a string of 1-63 characters");
    }

    const cJSON *host = cJSON_GetObjectItemCaseSensitive(root, "hostname");
    if (!cJSON_IsString(host) || !is_dns_label(host->valuestring)) {
        add_err(e, "hostname must be a single DNS label");
    }

    const cJSON *addrs = cJSON_GetObjectItemCaseSensitive(root, "addresses");
    if (!cJSON_IsArray(addrs) || cJSON_GetArraySize(addrs) == 0) {
        add_err(e, "addresses must be a non-empty list");
    } else {
        const cJSON *a;
        cJSON_ArrayForEach(a, addrs) {
            uint8_t ip[4];
            if (!cJSON_IsString(a) || !parse_ipv4(a->valuestring, ip)) {
                add_err(e, "not an IPv4 address: %s", cJSON_IsString(a) ? a->valuestring : "(non-string)");
            }
        }
    }

    const cJSON *port = cJSON_GetObjectItemCaseSensitive(root, "port");
    if (!cJSON_IsNumber(port) || port->valuedouble != floor(port->valuedouble) ||
            port->valuedouble < 1 || port->valuedouble > 65535) {
        add_err(e, "port must be an integer 1-65535");
    }

    const cJSON *txt = cJSON_GetObjectItemCaseSensitive(root, "txt");
    if (!cJSON_IsObject(txt)) {
        add_err(e, "txt must be an object");
        return;
    }
    if (has_duplicate_keys(txt, &dup)) {
        add_err(e, "duplicate txt key: %s", dup);
    }
    for (const cJSON *it = txt->child; it; it = it->next) {
        if (!cJSON_IsString(it)) {
            add_err(e, "txt[%s] must be a string", it->string);
        }
    }
    for (size_t i = 0; i < N_TXT_RULES; i++) {
        const cJSON *v = cJSON_GetObjectItemCaseSensitive(txt, TXT_RULES[i].key);
        if (!v) {
            add_err(e, "txt missing key: %s", TXT_RULES[i].key);
        } else if (cJSON_IsString(v) && !TXT_RULES[i].valid(v->valuestring)) {
            add_err(e, "txt[%s] has invalid value '%s'", TXT_RULES[i].key, v->valuestring);
        }
    }
}

static char *dup_str(const char *s)
{
    size_t n = strlen(s) + 1;
    char *d = malloc(n);
    if (d) {
        memcpy(d, s, n);
    }
    return d;
}

static bool fill(const cJSON *root, record_t *r)
{
    r->instance_name = dup_str(cJSON_GetObjectItemCaseSensitive(root, "instance_name")->valuestring);
    r->hostname = dup_str(cJSON_GetObjectItemCaseSensitive(root, "hostname")->valuestring);
    r->port = (uint16_t)cJSON_GetObjectItemCaseSensitive(root, "port")->valuedouble;
    if (!r->instance_name || !r->hostname) {
        return false;
    }

    const cJSON *addrs = cJSON_GetObjectItemCaseSensitive(root, "addresses");
    r->addresses = calloc((size_t)cJSON_GetArraySize(addrs), sizeof(*r->addresses));
    if (!r->addresses) {
        return false;
    }
    const cJSON *a;
    cJSON_ArrayForEach(a, addrs) {
        parse_ipv4(a->valuestring, r->addresses[r->n_addresses++]);
    }

    const cJSON *txt = cJSON_GetObjectItemCaseSensitive(root, "txt");
    r->txt = calloc((size_t)cJSON_GetArraySize(txt), sizeof(*r->txt));
    if (!r->txt) {
        return false;
    }
    for (const cJSON *it = txt->child; it; it = it->next) {
        record_txt_t *t = &r->txt[r->n_txt++];
        t->key = dup_str(it->string);
        t->value = dup_str(it->valuestring);
        if (!t->key || !t->value) {
            return false;
        }
    }
    return true;
}

static bool only_whitespace(const char *p, const char *end)
{
    for (; p < end; p++) {
        if (*p != ' ' && *p != '\t' && *p != '\n' && *p != '\r') {
            return false;
        }
    }
    return true;
}

bool record_parse(const char *json, size_t len, record_t *out, char *err, size_t err_len)
{
    errbuf_t e = {.buf = err, .len = err_len};
    memset(out, 0, sizeof(*out));
    if (err && err_len) {
        err[0] = '\0';
    }

    const char *end = NULL;
    cJSON *root = cJSON_ParseWithLengthOpts(json, len, &end, false);
    if (!root || !only_whitespace(end, json + len)) {
        add_err(&e, "invalid JSON");
        cJSON_Delete(root);
        return false;
    }
    validate(root, &e);
    if (e.count == 0 && !fill(root, out)) {
        add_err(&e, "out of memory");
        record_free(out);
    }
    cJSON_Delete(root);
    return e.count == 0;
}

void record_free(record_t *r)
{
    if (!r) {
        return;
    }
    free(r->instance_name);
    free(r->hostname);
    free(r->addresses);
    for (size_t i = 0; i < r->n_txt; i++) {
        free(r->txt[i].key);
        free(r->txt[i].value);
    }
    free(r->txt);
    memset(r, 0, sizeof(*r));
}

static const char *txt_lookup(const record_t *r, const char *key)
{
    for (size_t i = 0; i < r->n_txt; i++) {
        if (strcmp(r->txt[i].key, key) == 0) {
            return r->txt[i].value;
        }
    }
    return NULL;
}

bool record_equal(const record_t *a, const record_t *b)
{
    if (strcmp(a->instance_name, b->instance_name) != 0 || strcmp(a->hostname, b->hostname) != 0 ||
            a->port != b->port || a->n_addresses != b->n_addresses || a->n_txt != b->n_txt) {
        return false;
    }
    if (memcmp(a->addresses, b->addresses, a->n_addresses * sizeof(*a->addresses)) != 0) {
        return false;
    }
    for (size_t i = 0; i < a->n_txt; i++) {
        const char *v = txt_lookup(b, a->txt[i].key);
        if (!v || strcmp(v, a->txt[i].value) != 0) {
            return false;
        }
    }
    return true;
}
