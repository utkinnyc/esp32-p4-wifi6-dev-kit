#include "sdkconfig.h"
#if !CONFIG_ESP_HOSTED_CP_TARGET_ESP32C6 || !CONFIG_ESP_HOSTED_SDIO_HOST_INTERFACE || \
    CONFIG_ESP_HOSTED_SDIO_GPIO_RESET_SLAVE != 54 || CONFIG_ESP_HOSTED_SDIO_SLOT != 1 || \
    CONFIG_ESP_HOSTED_SDIO_PIN_CLK != 18 || CONFIG_ESP_HOSTED_SDIO_PIN_CMD != 19 || \
    CONFIG_ESP_HOSTED_SDIO_PIN_D0 != 14 || CONFIG_ESP_HOSTED_SDIO_PIN_D1 != 15 || \
    CONFIG_ESP_HOSTED_SDIO_PIN_D2 != 16 || CONFIG_ESP_HOSTED_SDIO_PIN_D3 != 17
#error "Expected Waveshare C6 over SDIO. Activate IDF 5.5 and regenerate sdkconfig"
#endif
#if CONFIG_BT_NIMBLE_NVS_PERSIST
#error "Persistent bonding is disabled for the lamp service"
#endif
#if !CONFIG_MBEDTLS_HARDWARE_AES
#error "The Rust adapter requires ESP-IDF hardware AES"
#endif
#include <stdatomic.h>
#if CONFIG_APP_BUILD_TYPE_APP_2NDBOOT
#include "esp_ota_ops.h"
#endif
#include <string.h>
#include "esp_hosted.h"
#include <stdio.h>
#include "esp_system.h"
#include "aes/esp_aes.h"
#include "esp_log.h"
#include "freertos/FreeRTOS.h"
#include "freertos/queue.h"
#include "nimble/nimble_port.h"
#include "nimble/nimble_port_freertos.h"
#include "host/ble_hs.h"
#include "host/util/util.h"
#include "adapter.h"
#include "targets.h"

_Static_assert(sizeof(esp_aes_context) == 34 && _Alignof(esp_aes_context) == 1,
               "ESP-IDF AES context changed. Regenerate main/esp_crypto.rs and review its layout");

#define REPORT(fmt, ...) printf("lamp-test: " fmt "\n", ##__VA_ARGS__)
#define UUID(suffix)                                                                                     \
    BLE_UUID128_INIT((suffix) & 255, (suffix) >> 8, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0)
static const ble_uuid128_t service = UUID(0x1910), tx = UUID(0x2b11), rx = UUID(0x2b10);
struct lamp {
    const char *suffix;
    ble_addr_t addr;
    bool found, duplicate;
    atomic_bool connected;
    QueueHandle_t events, packets;
    uint16_t conn, start, end, send_handle, recv_handle, recv_end, cccd;
};
static struct lamp lamps[] = {LAMP_TARGETS};
#define COUNT (sizeof lamps / sizeof *lamps)
_Static_assert(COUNT > 0 && COUNT <= 4 && CONFIG_BT_NIMBLE_MAX_CONNECTIONS >= COUNT,
               "Configure one to four lamps and rebuild with four NimBLE connections");
static QueueHandle_t control;
enum event { SYNC, SCAN, CONNECT, DISCOVER, SUBSCRIBE, DISCONNECT };
struct result {
    enum event kind;
    int status;
};
static uint8_t own_type;

static void signal_result(QueueHandle_t events, enum event kind, int status)
{
    struct result result = {kind, status};
    xQueueSend(events, &result, 0);
}

static bool wait_for(QueueHandle_t events, enum event kind, int rc, unsigned ms)
{
    struct result result;
    if (rc || !xQueueReceive(events, &result, pdMS_TO_TICKS(ms))) {
        REPORT("step %d failed to start (%d) or timed out", kind, rc);
        return false;
    }
    if (result.kind != kind || result.status) {
        REPORT("step %d got event %d, status %d", kind, result.kind, result.status);
        return false;
    }
    return true;
}

static void observe(const struct ble_gap_disc_desc *d)
{
    struct ble_hs_adv_fields f;
    const char prefix[] = "Govee_H6076_";
    if (ble_hs_adv_parse_fields(&f, d->data, d->length_data) || !f.name ||
        f.name_len != sizeof(prefix) - 1 + 4 || memcmp(f.name, prefix, sizeof(prefix) - 1))
        return;
    for (size_t i = 0; i < COUNT; i++) {
        struct lamp *l = &lamps[i];
        if (memcmp(f.name + sizeof(prefix) - 1, l->suffix, 4))
            continue;
        if (l->found && ble_addr_cmp(&l->addr, &d->addr))
            l->duplicate = true;
        if (!l->found)
            REPORT("lamp %u found, RSSI %d", (unsigned)i + 1, d->rssi);
        l->found = true;
        l->addr = d->addr;
    }
}

static int gap(struct ble_gap_event *e, void *arg)
{
    struct lamp *l = arg;
    uint8_t wire[20];
    switch (e->type) {
    case BLE_GAP_EVENT_DISC:
        observe(&e->disc);
        break;
    case BLE_GAP_EVENT_DISC_COMPLETE:
        signal_result(control, SCAN, e->disc_complete.reason);
        break;
    case BLE_GAP_EVENT_CONNECT:
        if (!e->connect.status) {
            l->conn = e->connect.conn_handle;
            l->start = l->end = l->recv_handle = l->recv_end = l->send_handle = l->cccd = 0;
            atomic_store(&l->connected, true);
        }
        signal_result(l->events, CONNECT, e->connect.status);
        break;
    case BLE_GAP_EVENT_DISCONNECT:
        if (e->disconnect.reason != BLE_HS_HCI_ERR(BLE_ERR_CONN_TERM_LOCAL))
            REPORT("lamp %u disconnect reason=%d", (unsigned)(l - lamps) + 1, e->disconnect.reason);
        signal_result(l->events, DISCONNECT, 0);
        atomic_store(&l->connected, false);
        break;
    case BLE_GAP_EVENT_NOTIFY_RX:
        if (e->notify_rx.conn_handle == l->conn && e->notify_rx.attr_handle == l->recv_handle &&
            OS_MBUF_PKTLEN(e->notify_rx.om) == 20 && !os_mbuf_copydata(e->notify_rx.om, 0, 20, wire))
            xQueueSend(l->packets, wire, 0);
        break;
    }
    return 0;
}

static int completed(struct lamp *l, int status)
{
    signal_result(l->events, DISCOVER, status == BLE_HS_EDONE ? 0 : status);
    return 0;
}

static int svc_cb(uint16_t c, const struct ble_gatt_error *err, const struct ble_gatt_svc *s, void *arg)
{
    struct lamp *l = arg;
    if (err->status)
        return completed(l, err->status);
    l->start = s->start_handle;
    l->end = s->end_handle;
    return 0;
}

static int chr_cb(uint16_t c, const struct ble_gatt_error *err, const struct ble_gatt_chr *ch, void *arg)
{
    struct lamp *l = arg;
    if (err->status)
        return completed(l, err->status);
    if (l->recv_handle && !l->recv_end)
        l->recv_end = ch->def_handle - 1;
    if (!ble_uuid_cmp(&ch->uuid.u, &tx.u))
        l->send_handle = ch->val_handle;
    if (!ble_uuid_cmp(&ch->uuid.u, &rx.u))
        l->recv_handle = ch->val_handle;
    return 0;
}

static int dsc_cb(uint16_t c, const struct ble_gatt_error *err, uint16_t val,
                  const struct ble_gatt_dsc *d, void *arg)
{
    struct lamp *l = arg;
    if (err->status)
        return completed(l, err->status);
    if (ble_uuid_u16(&d->uuid.u) == 0x2902)
        l->cccd = d->handle;
    return 0;
}

static int subscribed(uint16_t c, const struct ble_gatt_error *err, struct ble_gatt_attr *attr, void *arg)
{
    struct lamp *l = arg;
    signal_result(l->events, SUBSCRIBE, err->status);
    return 0;
}

bool ble_subscribe(uint32_t index)
{
    struct lamp *l = &lamps[index];
    if (!wait_for(l->events, DISCOVER, ble_gattc_disc_svc_by_uuid(l->conn, &service.u, svc_cb, l), 5000) || !l->start)
        return false;
    if (!wait_for(l->events, DISCOVER, ble_gattc_disc_all_chrs(l->conn, l->start, l->end, chr_cb, l), 5000) ||
        !l->recv_handle || !l->send_handle)
        return false;
    if (!wait_for(l->events, DISCOVER,
                  ble_gattc_disc_all_dscs(l->conn, l->recv_handle, l->recv_end ? l->recv_end : l->end, dsc_cb, l),
                  5000) ||
        !l->cccd)
        return false;
    const uint8_t enable[] = {1, 0};
    int rc = ble_gattc_write_flat(l->conn, l->cccd, enable, 2, subscribed, l);
    return wait_for(l->events, SUBSCRIBE, rc, 5000);
}

bool ble_send(uint32_t index, const uint8_t frame[20])
{
    struct lamp *l = &lamps[index];
    if (!atomic_load(&l->connected))
        return false;
    xQueueReset(l->packets);
    return !ble_gattc_write_no_rsp_flat(l->conn, l->send_handle, frame, 20);
}

bool ble_recv(uint32_t index, uint8_t frame[20], uint32_t timeout_ms)
{
    struct lamp *l = &lamps[index];
    return xQueueReceive(l->packets, frame, pdMS_TO_TICKS(timeout_ms)) == pdTRUE;
}

uint32_t probe_time_ms(void)
{
    return xTaskGetTickCount() * portTICK_PERIOD_MS;
}

static void host(void *arg) { nimble_port_run(); }
static void synced(void) { signal_result(control, SYNC, 0); }

void pause_ms(uint32_t ms) { vTaskDelay(pdMS_TO_TICKS(ms)); }

static bool start_host(void)
{
    control = xQueueCreate(2, sizeof(struct result));
    if (!control)
        return false;
    for (size_t i = 0; i < COUNT; i++) {
        lamps[i].events = xQueueCreate(8, sizeof(struct result));
        lamps[i].packets = xQueueCreate(10, 20);
        if (!lamps[i].events || !lamps[i].packets || strlen(lamps[i].suffix) != 4)
            return false;
        for (size_t j = 0; j < i; j++)
            if (!strcmp(lamps[i].suffix, lamps[j].suffix))
                return false;
    }
    esp_log_level_set("*", ESP_LOG_INFO);
    if (esp_hosted_connect_to_slave() != ESP_OK)
        return false;
    // Factory C6 already exposes BLE over SDIO. Newer FeatureControl RPCs timed out here.
    if (nimble_port_init() != ESP_OK)
        return false;
    ble_hs_cfg.sync_cb = synced;
    nimble_port_freertos_init(host);
    return wait_for(control, SYNC, 0, 12000) && !ble_hs_id_infer_auto(0, &own_type);
}

bool ble_scan(bool initial)
{
    for (size_t i = 0; i < COUNT; i++)
        lamps[i].found = lamps[i].duplicate = false;
    struct ble_gap_disc_params params = {.itvl = 0x50, .window = 0x50};
    if (!wait_for(control, SCAN, ble_gap_disc(own_type, initial ? 7000 : 2500, &params, gap, NULL), 9000))
        return false;
#if CONFIG_APP_BUILD_TYPE_APP_2NDBOOT
    // Health depends on the local radio, not on any lamp being powered.
    static bool verified;
    if (!verified) {
        esp_ota_img_states_t state;
        if (esp_ota_get_state_partition(esp_ota_get_running_partition(), &state) != ESP_OK)
            return false;
        if (state == ESP_OTA_IMG_PENDING_VERIFY && esp_ota_mark_app_valid_cancel_rollback() != ESP_OK)
            return false;
        verified = true;
    }
#endif
    return true;
}

bool ble_found(uint32_t index)
{
    return index < COUNT && lamps[index].found && !lamps[index].duplicate;
}

bool ble_connected(uint32_t index)
{
    return atomic_load(&lamps[index].connected);
}

int32_t ble_open(uint32_t index)
{
    if (!ble_found(index) || ble_connected(index) || ble_gap_conn_active())
        return -1;
    struct lamp *l = &lamps[index];
    xQueueReset(l->events);
    REPORT("connecting lamp %u", (unsigned)index + 1);
    int rc = ble_gap_connect(own_type, &l->addr, 7000, NULL, gap, l);
    struct result result;
    if (!rc) {
        if (!xQueueReceive(l->events, &result, pdMS_TO_TICKS(9000)) || result.kind != CONNECT)
            return -1;
        rc = result.status;
    }
    if (rc == BLE_HS_HCI_ERR(BLE_ERR_CONN_LIMIT)) {
        REPORT("C6 connection limit reached");
        return 1;
    }
    if (rc)
        REPORT("connect status %d", rc);
    return rc ? -1 : 0;
}

bool ble_close(uint32_t index)
{
    struct lamp *l = &lamps[index];
    if (ble_connected(index))
        ble_gap_terminate(l->conn, BLE_ERR_REM_USER_CONN_TERM);
    // Never reuse a callback context while the controller still owns its link.
    for (int i = 0; i < 60 && ble_connected(index); i++)
        pause_ms(50);
    return !ble_connected(index) && !ble_gap_conn_active();
}

void report_power(uint32_t index, bool on)
{
    REPORT("lamp %u power=%s", (unsigned)index + 1, on ? "on" : "off");
}

void report_round(uint32_t reads, uint32_t connected, uint32_t total)
{
    REPORT("read %u/%u, active %u, free heap %u", (unsigned)reads, (unsigned)total, (unsigned)connected,
           (unsigned)esp_get_free_heap_size());
}

void app_main(void)
{
#if CONFIG_APP_BUILD_TYPE_RAM
#ifdef CHECK_SAME_POWER
    const bool check_command = true;
#else
    const bool check_command = false;
#endif
    REPORT("Rust + ESP-IDF: %s", check_command ? "same-state command" : "read only");
    unsigned passed = start_host() ? run_lamps(COUNT, false, check_command) : 0;
    REPORT("DONE %u/%u", passed, (unsigned)COUNT);
#else
#ifdef CHECK_SAME_POWER
#error "Wall mode only reads lamp power"
#endif
    if (start_host()) {
        run_lamps(COUNT, true, false);
    }
    REPORT("BLE service stopped, restarting");
    pause_ms(5000);
    esp_restart();
#endif
}
