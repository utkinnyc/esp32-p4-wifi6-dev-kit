#include <inttypes.h>
#include <stdlib.h>
#include <string.h>

#include "esp_crt_bundle.h"
#include "esp_event.h"
#include "esp_hosted.h"
#include "esp_http_client.h"
#include "esp_log.h"
#include "esp_netif.h"
#include "esp_netif_sntp.h"
#include "esp_wifi.h"
#include "freertos/FreeRTOS.h"
#include "freertos/event_groups.h"
#include "freertos/task.h"
#include "mdns.h"
#include "nvs_flash.h"

#include "record.h"

#if !CONFIG_MBEDTLS_HAVE_TIME_DATE
#error "Enable certificate date checks (CONFIG_MBEDTLS_HAVE_TIME_DATE) in sdkconfig"
#endif

#define GOT_IP_BIT BIT0
#define MAX_RECORD_BYTES 8192

static const char *TAG = "p4-announcer";
static EventGroupHandle_t s_events;
static record_t s_current;
static bool s_announced;

static void on_net_event(void *arg, esp_event_base_t base, int32_t id, void *data)
{
    if (base == WIFI_EVENT && id == WIFI_EVENT_STA_START) {
        esp_wifi_connect();
    } else if (base == WIFI_EVENT && id == WIFI_EVENT_STA_DISCONNECTED) {
        const wifi_event_sta_disconnected_t *e = data;
        xEventGroupClearBits(s_events, GOT_IP_BIT);
        ESP_LOGW(TAG, "Wi-Fi disconnected (reason %d), reconnecting", e->reason);
        esp_wifi_connect();
    } else if (base == IP_EVENT && id == IP_EVENT_STA_GOT_IP) {
        const ip_event_got_ip_t *e = data;
        ESP_LOGI(TAG, "got IP " IPSTR, IP2STR(&e->ip_info.ip));
        xEventGroupSetBits(s_events, GOT_IP_BIT);
    }
}

/* Host/slave version compatibility with the factory C6 image is unverified, so log both. */
static void log_hosted_versions(void)
{
    ESP_LOGI(TAG, "esp_hosted host %d.%d.%d", ESP_HOSTED_VERSION_MAJOR_1, ESP_HOSTED_VERSION_MINOR_1,
             ESP_HOSTED_VERSION_PATCH_1);
    esp_hosted_coprocessor_fwver_t v = {0};
    if (esp_hosted_get_coprocessor_fwversion(&v) == ESP_OK) {
        ESP_LOGI(TAG, "C6 esp_hosted slave firmware %" PRIu32 ".%" PRIu32 ".%" PRIu32, v.major1, v.minor1, v.patch1);
    } else {
        ESP_LOGW(TAG, "C6 did not report its firmware version; see the transport log above");
    }
}

static void wifi_start(void)
{
    ESP_ERROR_CHECK(esp_netif_init());
    ESP_ERROR_CHECK(esp_event_loop_create_default());
    esp_netif_create_default_wifi_sta();
    ESP_ERROR_CHECK(esp_event_handler_instance_register(WIFI_EVENT, ESP_EVENT_ANY_ID, on_net_event, NULL, NULL));
    ESP_ERROR_CHECK(esp_event_handler_instance_register(IP_EVENT, IP_EVENT_STA_GOT_IP, on_net_event, NULL, NULL));

    wifi_init_config_t init = WIFI_INIT_CONFIG_DEFAULT();
    ESP_ERROR_CHECK(esp_wifi_init(&init));
    log_hosted_versions();

    wifi_config_t cfg = {0};
    const char *ssid = CONFIG_ANNOUNCER_WIFI_SSID;
    const char *pass = CONFIG_ANNOUNCER_WIFI_PASSWORD;
    memcpy(cfg.sta.ssid, ssid, strnlen(ssid, sizeof(cfg.sta.ssid)));
    memcpy(cfg.sta.password, pass, strnlen(pass, sizeof(cfg.sta.password)));
    cfg.sta.threshold.authmode = pass[0] ? WIFI_AUTH_WPA2_PSK : WIFI_AUTH_OPEN;
    ESP_ERROR_CHECK(esp_wifi_set_mode(WIFI_MODE_STA));
    ESP_ERROR_CHECK(esp_wifi_set_config(WIFI_IF_STA, &cfg));
    ESP_ERROR_CHECK(esp_wifi_start());
}

/* Returns a NUL-terminated body the caller frees, or NULL. */
static char *fetch_record(size_t *out_len)
{
    esp_http_client_config_t cfg = {
        .url = CONFIG_ANNOUNCER_RECORD_URL,
        .timeout_ms = 10000,
        .crt_bundle_attach = esp_crt_bundle_attach,
        .disable_auto_redirect = true,
    };
    esp_http_client_handle_t client = esp_http_client_init(&cfg);
    if (!client) {
        return NULL;
    }
    char *buf = NULL;
    size_t len = 0;
    esp_err_t err = esp_http_client_open(client, 0);
    if (err != ESP_OK) {
        ESP_LOGW(TAG, "fetch: %s", esp_err_to_name(err));
        goto done;
    }
    esp_http_client_fetch_headers(client);
    int status = esp_http_client_get_status_code(client);
    if (status != 200) {
        ESP_LOGW(TAG, "fetch: HTTP %d", status);
        goto done;
    }
    buf = malloc(MAX_RECORD_BYTES + 2);
    if (!buf) {
        goto done;
    }
    for (;;) {
        int n = esp_http_client_read(client, buf + len, MAX_RECORD_BYTES + 1 - len);
        if (n < 0) {
            ESP_LOGW(TAG, "fetch: read error");
            goto fail;
        }
        if (n == 0) {
            break;
        }
        len += (size_t)n;
        if (len > MAX_RECORD_BYTES) {
            ESP_LOGW(TAG, "fetch: record larger than %d bytes", MAX_RECORD_BYTES);
            goto fail;
        }
    }
    if (!esp_http_client_is_complete_data_received(client)) {
        ESP_LOGW(TAG, "fetch: incomplete body");
        goto fail;
    }
    buf[len] = '\0';
    *out_len = len;
    goto done;
fail:
    free(buf);
    buf = NULL;
done:
    esp_http_client_close(client);
    esp_http_client_cleanup(client);
    return buf;
}

static esp_err_t announce(const record_t *r)
{
    esp_err_t err = ESP_ERR_NO_MEM;
    mdns_ip_addr_t *addrs = calloc(r->n_addresses, sizeof(*addrs));
    mdns_txt_item_t *txt = calloc(r->n_txt, sizeof(*txt));
    if (!addrs || !txt) {
        goto out;
    }
    for (size_t i = 0; i < r->n_addresses; i++) {
        const uint8_t *o = r->addresses[i];
        addrs[i].addr.type = ESP_IPADDR_TYPE_V4;
        addrs[i].addr.u_addr.ip4.addr = ESP_IP4TOADDR(o[0], o[1], o[2], o[3]);
        addrs[i].next = i + 1 < r->n_addresses ? &addrs[i + 1] : NULL;
    }
    for (size_t i = 0; i < r->n_txt; i++) {
        txt[i].key = r->txt[i].key;
        txt[i].value = r->txt[i].value;
    }
    err = mdns_delegate_hostname_add(r->hostname, addrs);
    if (err == ESP_OK) {
        err = mdns_service_add_for_host(r->instance_name, "_hap", "_tcp", r->hostname, r->port, txt, r->n_txt);
        if (err != ESP_OK) {
            mdns_delegate_hostname_remove(r->hostname);
        }
    }
out:
    free(addrs);
    free(txt);
    return err;
}

static void withdraw(const record_t *r)
{
    mdns_service_remove_for_host(r->instance_name, "_hap", "_tcp", r->hostname);
    mdns_delegate_hostname_remove(r->hostname);
}

static const char *txt_value(const record_t *r, const char *key)
{
    for (size_t i = 0; i < r->n_txt; i++) {
        if (strcmp(r->txt[i].key, key) == 0) {
            return r->txt[i].value;
        }
    }
    return "?";
}

/* On any failure the last good record stays announced. */
static void poll_once(void)
{
    size_t len = 0;
    char *json = fetch_record(&len);
    if (!json) {
        ESP_LOGW(TAG, "fetch failed%s", s_announced ? ", keeping last good record" : "");
        return;
    }
    record_t next;
    char err[256];
    bool ok = record_parse(json, len, &next, err, sizeof(err));
    free(json);
    if (!ok) {
        ESP_LOGW(TAG, "record rejected: %s%s", err, s_announced ? "; keeping last good record" : "");
        return;
    }
    if (s_announced && record_equal(&s_current, &next)) {
        record_free(&next);
        return;
    }

    if (s_announced) {
        withdraw(&s_current);
    }
    esp_err_t e = announce(&next);
    if (e != ESP_OK) {
        ESP_LOGE(TAG, "announce failed: %s", esp_err_to_name(e));
        record_free(&next);
        if (s_announced && announce(&s_current) != ESP_OK) {
            ESP_LOGE(TAG, "re-announcing the previous record failed too");
            record_free(&s_current);
            s_announced = false;
        }
        return;
    }
    record_free(&s_current);
    s_current = next;
    s_announced = true;
    ESP_LOGI(TAG, "announcing \"%s\" at %s.local:%u (%u address%s, c#=%s sf=%s)", s_current.instance_name,
             s_current.hostname, s_current.port, (unsigned)s_current.n_addresses,
             s_current.n_addresses == 1 ? "" : "es", txt_value(&s_current, "c#"), txt_value(&s_current, "sf"));
}

void app_main(void)
{
    if (!CONFIG_ANNOUNCER_WIFI_SSID[0] || strncmp(CONFIG_ANNOUNCER_RECORD_URL, "https://", 8) != 0) {
        ESP_LOGE(TAG, "Set the Wi-Fi SSID and HTTPS record URL in menuconfig (P4 announcer)");
        return;
    }
    esp_err_t err = nvs_flash_init();
    if (err == ESP_ERR_NVS_NO_FREE_PAGES || err == ESP_ERR_NVS_NEW_VERSION_FOUND) {
        ESP_ERROR_CHECK(nvs_flash_erase());
        err = nvs_flash_init();
    }
    ESP_ERROR_CHECK(err);

    s_events = xEventGroupCreate();
    wifi_start();
    ESP_ERROR_CHECK(mdns_init());
    ESP_ERROR_CHECK(mdns_hostname_set(CONFIG_ANNOUNCER_HOSTNAME));

    // A cold boot has no reliable wall clock for certificate validity checks.
    xEventGroupWaitBits(s_events, GOT_IP_BIT, pdFALSE, pdTRUE, portMAX_DELAY);
    esp_sntp_config_t time_cfg = ESP_NETIF_SNTP_DEFAULT_CONFIG("pool.ntp.org");
    ESP_ERROR_CHECK(esp_netif_sntp_init(&time_cfg));
    while (esp_netif_sntp_sync_wait(pdMS_TO_TICKS(15000)) != ESP_OK) {
        ESP_LOGW(TAG, "Waiting for network time before the first HTTPS request");
    }

    for (;;) {
        xEventGroupWaitBits(s_events, GOT_IP_BIT, pdFALSE, pdTRUE, portMAX_DELAY);
        poll_once();
        vTaskDelay(pdMS_TO_TICKS(CONFIG_ANNOUNCER_POLL_SECONDS * 1000));
    }
}
