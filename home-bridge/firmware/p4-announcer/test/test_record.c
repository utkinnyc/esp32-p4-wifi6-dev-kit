/* Host test for main/record.c.
 * Usage: test_record FILE...  (files named valid-* must pass, invalid-* must fail) */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "record.h"

static int failures;

#define CHECK(cond, ...) do { \
        if (!(cond)) { failures++; printf("FAIL %s:%d: ", __FILE__, __LINE__); printf(__VA_ARGS__); printf("\n"); } \
    } while (0)

static char *read_file(const char *path, size_t *len)
{
    FILE *f = fopen(path, "rb");
    if (!f) {
        return NULL;
    }
    fseek(f, 0, SEEK_END);
    long n = ftell(f);
    fseek(f, 0, SEEK_SET);
    char *buf = malloc((size_t)n + 1);
    if (buf && fread(buf, 1, (size_t)n, f) != (size_t)n) {
        free(buf);
        buf = NULL;
    }
    fclose(f);
    if (buf) {
        buf[n] = '\0';
        *len = (size_t)n;
    }
    return buf;
}

static void check_fixture(const char *path)
{
    const char *base = strrchr(path, '/') ? strrchr(path, '/') + 1 : path;
    int expect_valid = strncmp(base, "valid-", 6) == 0;
    if (!expect_valid && strncmp(base, "invalid-", 8) != 0) {
        CHECK(0, "%s: fixture name must start with valid- or invalid-", path);
        return;
    }
    size_t len;
    char *json = read_file(path, &len);
    CHECK(json, "%s: cannot read", path);
    if (!json) {
        return;
    }
    char err[512];
    record_t r;
    int ok = record_parse(json, len, &r, err, sizeof(err));
    CHECK(ok == expect_valid, "%s: expected %s, got %s (%s)", path,
          expect_valid ? "valid" : "invalid", ok ? "valid" : "invalid", err);
    printf("%s %s%s%s\n", ok == expect_valid ? "ok  " : "BAD ", path, ok ? "" : ": ", err);
    record_free(&r);
    free(json);
}

typedef struct {
    const char *schema_version, *instance_name, *hostname, *addresses, *port, *txt, *extra;
} fields_t;

#define TXT_OK "{\"c#\":\"4\",\"ff\":\"0\",\"id\":\"0E:5F:66:56:A3:BA\",\"md\":\"homebridge\",\"pv\":\"1.1\"," \
               "\"s#\":\"1\",\"sf\":\"1\",\"ci\":\"2\",\"sh\":\"3E6uBw==\"}"

static int parse_fields(fields_t f, record_t *r, char *err, size_t err_len)
{
    char json[1024];
    snprintf(json, sizeof(json),
             "{\"schema_version\":%s,\"instance_name\":%s,\"hostname\":%s,\"addresses\":%s,\"port\":%s,\"txt\":%s%s}",
             f.schema_version ? f.schema_version : "1",
             f.instance_name ? f.instance_name : "\"Homebridge A3BA 0694\"",
             f.hostname ? f.hostname : "\"homebridge-vps\"",
             f.addresses ? f.addresses : "[\"203.0.113.10\"]",
             f.port ? f.port : "51826",
             f.txt ? f.txt : TXT_OK,
             f.extra ? f.extra : "");
    return record_parse(json, strlen(json), r, err, err_len);
}

static void expect(int want_valid, fields_t f, const char *what)
{
    char err[512];
    record_t r;
    int ok = parse_fields(f, &r, err, sizeof(err));
    CHECK(ok == want_valid, "%s: expected %s (%s)", what, want_valid ? "valid" : "invalid", err);
    record_free(&r);
}

static void rule_cases(void)
{
    expect(1, (fields_t){0}, "baseline");
    expect(1, (fields_t){.instance_name = "\"\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9"
                                          "\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9"
                                          "\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9"
                                          "\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9"
                                          "\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9"
                                          "\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9"
                                          "\xc3\xa9\xc3\xa9\xc3\xa9\""}, "63 two-byte characters");
    expect(1, (fields_t){.addresses = "[\"0.0.0.0\",\"255.255.255.255\"]"}, "edge addresses");
    expect(1, (fields_t){.port = "1"}, "port 1");
    expect(1, (fields_t){.port = "65535"}, "port 65535");
    expect(1, (fields_t){.hostname = "\"a\""}, "one-char hostname");
    expect(1, (fields_t){.txt = "{\"c#\":\"4\",\"ff\":\"0\",\"id\":\"0E:5F:66:56:A3:BA\",\"md\":\"x\",\"pv\":\"1.1\","
                                "\"s#\":\"1\",\"sf\":\"0\",\"ci\":\"2\",\"sh\":\"3E6uBw==\",\"extra\":\"ok\"}"}, "extra txt key");

    expect(0, (fields_t){.schema_version = "2"}, "schema_version 2");
    expect(0, (fields_t){.schema_version = "\"1\""}, "schema_version string");
    expect(0, (fields_t){.instance_name = "\"\""}, "empty instance_name");
    expect(0, (fields_t){.instance_name = "\"0123456789012345678901234567890123456789012345678901234567890123\""}, "64-char instance_name");
    expect(0, (fields_t){.hostname = "\"homebridge.vps\""}, "dotted hostname");
    expect(0, (fields_t){.hostname = "\"-host\""}, "leading hyphen");
    expect(0, (fields_t){.hostname = "\"host-\""}, "trailing hyphen");
    expect(0, (fields_t){.hostname = "\"host\\n\""}, "hostname with trailing newline");
    expect(0, (fields_t){.hostname = "\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\""}, "64-char hostname");
    expect(0, (fields_t){.addresses = "[]"}, "empty addresses");
    expect(0, (fields_t){.addresses = "\"203.0.113.10\""}, "addresses not a list");
    expect(0, (fields_t){.addresses = "[\"01.2.3.4\"]"}, "leading zero octet");
    expect(0, (fields_t){.addresses = "[\"1.2.3\"]"}, "three octets");
    expect(0, (fields_t){.addresses = "[\"1.2.3.4.5\"]"}, "five octets");
    expect(0, (fields_t){.addresses = "[\"256.1.1.1\"]"}, "octet > 255");
    expect(0, (fields_t){.addresses = "[\"1.2.3.4 \"]"}, "trailing space");
    expect(0, (fields_t){.addresses = "[\"::1\"]"}, "IPv6");
    expect(0, (fields_t){.port = "0"}, "port 0");
    expect(0, (fields_t){.port = "65536"}, "port 65536");
    expect(0, (fields_t){.port = "1.5"}, "fractional port");
    expect(0, (fields_t){.port = "true"}, "boolean port");
    expect(0, (fields_t){.port = "\"51826\""}, "string port");
    expect(0, (fields_t){.txt = "[]"}, "txt not an object");
    expect(0, (fields_t){.txt = "{\"c#\":\"4\",\"ff\":\"0\",\"id\":\"0E:5F:66:56:A3:BA\",\"md\":\"x\",\"pv\":\"1.1\","
                                "\"s#\":\"1\",\"sf\":\"0\",\"ci\":\"2\"}"}, "txt missing sh");
    expect(0, (fields_t){.txt = "{\"c#\":4,\"ff\":\"0\",\"id\":\"0E:5F:66:56:A3:BA\",\"md\":\"x\",\"pv\":\"1.1\","
                                "\"s#\":\"1\",\"sf\":\"0\",\"ci\":\"2\",\"sh\":\"3E6uBw==\"}"}, "numeric c#");
    expect(0, (fields_t){.txt = "{\"c#\":\"0\",\"ff\":\"0\",\"id\":\"0E:5F:66:56:A3:BA\",\"md\":\"x\",\"pv\":\"1.1\","
                                "\"s#\":\"1\",\"sf\":\"0\",\"ci\":\"2\",\"sh\":\"3E6uBw==\"}"}, "c# zero");
    expect(0, (fields_t){.txt = "{\"c#\":\"4\",\"ff\":\"0\",\"id\":\"0e:5f:66:56:a3:ba\",\"md\":\"x\",\"pv\":\"1.1\","
                                "\"s#\":\"1\",\"sf\":\"0\",\"ci\":\"2\",\"sh\":\"3E6uBw==\"}"}, "lowercase id");
    expect(0, (fields_t){.txt = "{\"c#\":\"4\",\"ff\":\"0\",\"id\":\"0E:5F:66:56:A3:BA\",\"md\":\"\",\"pv\":\"1.1\","
                                "\"s#\":\"1\",\"sf\":\"0\",\"ci\":\"2\",\"sh\":\"3E6uBw==\"}"}, "empty md");
    expect(0, (fields_t){.txt = "{\"c#\":\"4\",\"ff\":\"0\",\"id\":\"0E:5F:66:56:A3:BA\",\"md\":\"x\",\"pv\":\"1\","
                                "\"s#\":\"1\",\"sf\":\"0\",\"ci\":\"2\",\"sh\":\"3E6uBw==\"}"}, "pv without dot");
    expect(0, (fields_t){.txt = "{\"c#\":\"4\",\"ff\":\"0\",\"id\":\"0E:5F:66:56:A3:BA\",\"md\":\"x\",\"pv\":\"1.1\","
                                "\"s#\":\"1\",\"sf\":\"2\",\"ci\":\"2\",\"sh\":\"3E6uBw==\"}"}, "sf 2");
    expect(0, (fields_t){.txt = "{\"c#\":\"4\",\"ff\":\"0\",\"id\":\"0E:5F:66:56:A3:BA\",\"md\":\"x\",\"pv\":\"1.1\","
                                "\"s#\":\"1\",\"sf\":\"0\",\"ci\":\"2\",\"sh\":\"3E6uBw=\"}"}, "short sh");
    expect(0, (fields_t){.txt = "{\"c#\":\"4\",\"ff\":\"0\",\"id\":\"0E:5F:66:56:A3:BA\",\"md\":\"x\",\"pv\":\"1.1\","
                                "\"s#\":\"1\",\"sf\":\"0\",\"ci\":\"2\",\"sh\":\"3E6uBw==\",\"extra\":1}"}, "non-string extra txt");
    expect(0, (fields_t){.extra = ",\"bonus\":1"}, "unknown top-level key");
    expect(0, (fields_t){.extra = ",\"port\":1"}, "duplicate top-level key");

    char err[256];
    record_t r;
    const char *missing = "{\"schema_version\":1}";
    CHECK(!record_parse(missing, strlen(missing), &r, err, sizeof(err)), "missing keys accepted");
    CHECK(strstr(err, "missing key: hostname"), "missing-key message: %s", err);
    const char *garbage = "{\"schema_version\":1} x";
    CHECK(!record_parse(garbage, strlen(garbage), &r, err, sizeof(err)), "trailing garbage accepted");
    CHECK(!record_parse("[]", 2, &r, err, sizeof(err)), "array root accepted");
    CHECK(!record_parse("", 0, &r, err, sizeof(err)), "empty input accepted");
}

static void equality_cases(void)
{
    char err[256];
    record_t a, b;
    const char *reordered = "{\"ci\":\"2\",\"sh\":\"3E6uBw==\",\"sf\":\"1\",\"s#\":\"1\",\"pv\":\"1.1\",\"md\":\"homebridge\","
                            "\"id\":\"0E:5F:66:56:A3:BA\",\"ff\":\"0\",\"c#\":\"4\"}";

    parse_fields((fields_t){0}, &a, err, sizeof(err));
    parse_fields((fields_t){.txt = reordered}, &b, err, sizeof(err));
    CHECK(record_equal(&a, &b) && record_equal(&b, &a), "TXT order must not matter");
    record_free(&b);

    const fields_t changed[] = {
        {.instance_name = "\"Other\""},
        {.hostname = "\"other\""},
        {.port = "51827"},
        {.addresses = "[\"203.0.113.11\"]"},
        {.addresses = "[\"203.0.113.10\",\"198.51.100.7\"]"},
        {.txt = "{\"c#\":\"5\",\"ff\":\"0\",\"id\":\"0E:5F:66:56:A3:BA\",\"md\":\"homebridge\",\"pv\":\"1.1\","
                "\"s#\":\"1\",\"sf\":\"1\",\"ci\":\"2\",\"sh\":\"3E6uBw==\"}"},
        {.txt = "{\"c#\":\"4\",\"ff\":\"0\",\"id\":\"0E:5F:66:56:A3:BA\",\"md\":\"homebridge\",\"pv\":\"1.1\","
                "\"s#\":\"1\",\"sf\":\"1\",\"ci\":\"2\",\"sh\":\"3E6uBw==\",\"x\":\"y\"}"},
    };
    for (size_t i = 0; i < sizeof(changed) / sizeof(changed[0]); i++) {
        CHECK(parse_fields(changed[i], &b, err, sizeof(err)), "case %zu should parse: %s", i, err);
        CHECK(!record_equal(&a, &b) && !record_equal(&b, &a), "change %zu not detected", i);
        record_free(&b);
    }

    CHECK(a.n_addresses == 1 && a.addresses[0][0] == 203 && a.addresses[0][1] == 0 &&
          a.addresses[0][2] == 113 && a.addresses[0][3] == 10, "address bytes");
    CHECK(a.port == 51826, "port value");
    record_free(&a);
}

int main(int argc, char **argv)
{
    if (argc < 2) {
        fprintf(stderr, "usage: %s FILE...\n", argv[0]);
        return 2;
    }
    for (int i = 1; i < argc; i++) {
        check_fixture(argv[i]);
    }
    rule_cases();
    equality_cases();
    printf("%s (%d failure%s)\n", failures ? "FAILED" : "PASSED", failures, failures == 1 ? "" : "s");
    return failures ? 1 : 0;
}
