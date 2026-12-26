#include "sdkconfig.h"
#if !CONFIG_APP_BUILD_TYPE_RAM || CONFIG_BT_NIMBLE_NVS_PERSIST
#error "RAM build without persistent bonding required"
#endif
#include <string.h>
#include "esp_hosted.h"
#include <stdio.h>
#include "esp_system.h"
#include "esp_log.h"
#include "freertos/FreeRTOS.h"
#include "freertos/queue.h"
#include "nimble/nimble_port.h"
#include "nimble/nimble_port_freertos.h"
#include "host/ble_hs.h"
#include "host/util/util.h"
#include "lamp_frame.h"
#include "targets.h"

#define REPORT(fmt, ...) printf("lamp-test: " fmt "\n", ##__VA_ARGS__)
#define UUID(suffix)                                                                                     \
    BLE_UUID128_INIT((suffix) & 255, (suffix) >> 8, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0)
static const ble_uuid128_t service = UUID(0x1910), tx = UUID(0x2b11), rx = UUID(0x2b10);
struct lamp {
    const char *suffix;
    ble_addr_t addr;
    bool found, duplicate;
};
static struct lamp lamps[] = {LAMP_TARGETS};
static QueueHandle_t events, packets;
enum event { SYNC, SCAN, CONNECT, DISCOVER, SUBSCRIBE, DISCONNECT };
struct result {
    enum event kind;
    int status;
};
static uint16_t conn, start, end, send_handle, recv_handle, recv_end, cccd;
static uint8_t own_type;

static void signal_result(enum event kind, int status)
{
    struct result result = {kind, status};
    xQueueSend(events, &result, 0);
}

static bool wait_for(enum event kind, int rc, unsigned ms)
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
    for (size_t i = 0; i < sizeof lamps / sizeof *lamps; i++) {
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
    uint8_t wire[20];
    switch (e->type) {
    case BLE_GAP_EVENT_DISC:
        observe(&e->disc);
        break;
    case BLE_GAP_EVENT_DISC_COMPLETE:
        signal_result(SCAN, 0);
        break;
    case BLE_GAP_EVENT_CONNECT:
        conn = e->connect.conn_handle;
        signal_result(CONNECT, e->connect.status);
        break;
    case BLE_GAP_EVENT_DISCONNECT:
        if (e->disconnect.reason != BLE_HS_HCI_ERR(BLE_ERR_CONN_TERM_LOCAL))
            REPORT("disconnect reason=%d", e->disconnect.reason);
        signal_result(DISCONNECT, 0);
        break;
    case BLE_GAP_EVENT_NOTIFY_RX:
        if (e->notify_rx.conn_handle == conn && e->notify_rx.attr_handle == recv_handle &&
            OS_MBUF_PKTLEN(e->notify_rx.om) == 20 && !os_mbuf_copydata(e->notify_rx.om, 0, 20, wire))
            xQueueSend(packets, wire, 0);
        break;
    }
    return 0;
}

static int completed(int status)
{
    signal_result(DISCOVER, status == BLE_HS_EDONE ? 0 : status);
    return 0;
}

static int svc_cb(uint16_t c, const struct ble_gatt_error *err, const struct ble_gatt_svc *s, void *arg)
{
    if (err->status)
        return completed(err->status);
    start = s->start_handle;
    end = s->end_handle;
    return 0;
}

static int chr_cb(uint16_t c, const struct ble_gatt_error *err, const struct ble_gatt_chr *ch, void *arg)
{
    if (err->status)
        return completed(err->status);
    if (recv_handle && !recv_end)
        recv_end = ch->def_handle - 1;
    if (!ble_uuid_cmp(&ch->uuid.u, &tx.u))
        send_handle = ch->val_handle;
    if (!ble_uuid_cmp(&ch->uuid.u, &rx.u))
        recv_handle = ch->val_handle;
    return 0;
}

static int dsc_cb(uint16_t c, const struct ble_gatt_error *err, uint16_t val,
                  const struct ble_gatt_dsc *d, void *arg)
{
    if (err->status)
        return completed(err->status);
    if (ble_uuid_u16(&d->uuid.u) == 0x2902)
        cccd = d->handle;
    return 0;
}

static int subscribed(uint16_t c, const struct ble_gatt_error *err, struct ble_gatt_attr *attr, void *arg)
{
    signal_result(SUBSCRIBE, err->status);
    return 0;
}

static bool subscribe(void)
{
    start = end = recv_handle = recv_end = send_handle = cccd = 0;
    if (!wait_for(DISCOVER, ble_gattc_disc_svc_by_uuid(conn, &service.u, svc_cb, NULL), 5000) || !start)
        return false;
    if (!wait_for(DISCOVER, ble_gattc_disc_all_chrs(conn, start, end, chr_cb, NULL), 5000) ||
        !recv_handle || !send_handle)
        return false;
    if (!wait_for(DISCOVER,
                  ble_gattc_disc_all_dscs(conn, recv_handle, recv_end ? recv_end : end, dsc_cb, NULL),
                  5000) ||
        !cccd)
        return false;
    const uint8_t enable[] = {1, 0};
    return wait_for(SUBSCRIBE, ble_gattc_write_flat(conn, cccd, enable, 2, subscribed, NULL), 5000);
}

static bool exchange(uint8_t request[20], const uint8_t key[16], uint8_t op, uint8_t sub,
                     uint8_t reply[20], unsigned ms)
{
    uint8_t wire[20];
    xQueueReset(packets);
    if (ble_gattc_write_no_rsp_flat(conn, send_handle, request, 20))
        return false;
    TickType_t started = xTaskGetTickCount(), elapsed = 0, limit = pdMS_TO_TICKS(ms);
    while (elapsed < limit && xQueueReceive(packets, wire, limit - elapsed)) {
        if (lamp_decode(key, wire, reply) && reply[0] == op && reply[1] == sub)
            return true;
        elapsed = xTaskGetTickCount() - started;
    }
    return false;
}

static bool probe(unsigned index)
{
    uint8_t request[20], reply[20], key[16];
    if (!subscribe())
        return false;
    if (!lamp_handshake(1, request) || !exchange(request, lamp_initial_key, 0xe7, 1, reply, 6000))
        return false;
    memcpy(key, reply + 2, sizeof key);
    if (!lamp_handshake(2, request))
        return false;
    // The lamp can accept the session even if its second confirmation is late.
    exchange(request, lamp_initial_key, 0xe7, 2, reply, 1000);
    if (!lamp_query(key, request) || !exchange(request, key, 0xaa, 1, reply, 2200) || reply[2] > 1)
        return false;
    const bool on = reply[2];
    REPORT("lamp %u power=%s", index, on ? "on" : "off");
#ifdef CHECK_SAME_POWER
    if (!lamp_power(key, on, request) || !exchange(request, key, 0x33, 1, reply, 2200))
        return false;
    if (!lamp_query(key, request) || !exchange(request, key, 0xaa, 1, reply, 2200) || reply[2] != on)
        return false;
    REPORT("lamp %u same-state command acknowledged, readback matches", index);
#endif
    return true;
}

static void host(void *arg) { nimble_port_run(); }
static void synced(void) { signal_result(SYNC, 0); }

void app_main(void)
{
    REPORT("P4 RAM test, free heap %u", (unsigned)esp_get_free_heap_size());
    events = xQueueCreate(8, sizeof(struct result));
    packets = xQueueCreate(10, 20);
    if (!events || !packets)
        return;
    esp_log_level_set("*", ESP_LOG_INFO);
    esp_hosted_connect_to_slave();
    // Factory C6 already exposes BLE over SDIO. Newer FeatureControl RPCs timed out here.
    REPORT("Using the running C6 Bluetooth controller");
    if (nimble_port_init() != ESP_OK) {
        REPORT("NimBLE init failed");
        return;
    }
    ble_hs_cfg.sync_cb = synced;
    nimble_port_freertos_init(host);
    if (!wait_for(SYNC, 0, 12000) || ble_hs_id_infer_auto(0, &own_type))
        return;
    REPORT("BLE ready, scanning");
    struct ble_gap_disc_params params = {.itvl = 0x50, .window = 0x50};
    if (!wait_for(SCAN, ble_gap_disc(own_type, 7000, &params, gap, NULL), 9000))
        return;
    unsigned passed = 0;
    for (size_t i = 0; i < sizeof lamps / sizeof *lamps; i++) {
        struct lamp *l = &lamps[i];
        if (!l->found || l->duplicate)
            continue;
        REPORT("connecting lamp %u", (unsigned)i + 1);
        if (!wait_for(CONNECT, ble_gap_connect(own_type, &l->addr, 7000, NULL, gap, NULL), 9000)) {
            // A connection can drop before the CONNECT event. Retry before sending any command.
            if (ble_gap_conn_active())
                break;
            vTaskDelay(pdMS_TO_TICKS(300));
            if (!wait_for(CONNECT, ble_gap_connect(own_type, &l->addr, 7000, NULL, gap, NULL), 9000))
                continue;
        }
        if (probe(i + 1))
            passed++;
        else
            REPORT("lamp %u failed", (unsigned)i + 1);
        if (!wait_for(DISCONNECT, ble_gap_terminate(conn, BLE_ERR_REM_USER_CONN_TERM), 3000))
            break;
    }
    REPORT("DONE %u/%u", passed, (unsigned)(sizeof lamps / sizeof *lamps));
}
