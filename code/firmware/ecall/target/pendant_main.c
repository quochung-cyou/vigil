/*
 * The E-Call pendant on a CC1312R (FreeRTOS, TI drivers): the glue between the
 * radio, the button, the buzz output and the flash, and the tested state machine
 * (ecall_pendant.c), frames (ecall_frame.c) and counter store (ecall_counter.c).
 *
 * - The button's falling edge is a press; still held after 3 s with an alarm open, a cancel.
 * - Every frame goes out as frame.rs's 17 bytes, the radio's own CRC and length field off,
 *   then the radio listens 30 ms (ECALL_ACK_WINDOW_MS) for an 18-byte acknowledgement,
 *   chained on the radio core.
 * - Before a frame with a new counter goes on air, the counter store covers it in flash.
 * - Pairing: the pendant id, key and the dock's carrier correction are written at the dock
 *   into the pairing sector, with a CRC-16. A pendant with no valid pairing never transmits;
 *   it blinks its buzz output. The dock erases the carrier journal when it writes a pairing.
 * - The carrier (ecall_carrier.h): the radio runs on the correction from flash (the journal's
 *   latest, else the pairing's). An ack's correction, once taken by the state machine, is kept
 *   in flash first and then posted as a new CMD_FS; TI's RF driver keeps the last posted
 *   CMD_FS and runs it at every radio power-up (RFCC26X2_multiMode.c RF_cacheFsCmd).
 *   UNVERIFIED ON HARDWARE: that the carrier moves by the word's step (a frequency counter
 *   on the first boards), and that a retune between packets keeps the synthesiser in lock.
 */
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

#include <ti/devices/DeviceFamily.h>
#include DeviceFamily_constructPath(driverlib/aon_batmon.h)
#include DeviceFamily_constructPath(driverlib/rf_data_entry.h)
#include DeviceFamily_constructPath(driverlib/rf_prop_mailbox.h)
#include <ti/drivers/GPIO.h>
#include <ti/drivers/NVS.h>
#include <ti/drivers/dpl/ClockP.h>
#include <ti/drivers/dpl/SemaphoreP.h>
#include <ti/drivers/rf/RF.h>

#include "RFQueue.h"
#include "ti_drivers_config.h"
#include "ti_radio_config.h"

#include "../ecall_carrier.h"
#include "../ecall_counter.h"
#include "../ecall_frame.h"
#include "../ecall_pendant.h"

/* The NVS region (pendant.syscfg, 0x4C000): sectors 0 and 1 the carrier journal, 2 and 3 the
   counter journal (at 0x50000, where it has always been), sector 4 the pairing. */
#define CARRIER_SECTORS 0u
#define COUNTER_SECTORS 2u
#define PAIRING_SECTOR 4u
#define PAIRING_BYTES 24u
#define HOLD_TO_CANCEL_MS 3000u
#define BUZZ_ON_MS 200u
#define BUZZ_OFF_MS 200u

static NVS_Handle nvs;
static uint32_t sector_size;
static RF_Object rf_object;
static RF_Handle rf;
static SemaphoreP_Handle wake;
static volatile bool pressed, released;
static volatile uint64_t pressed_at_ms;

/* The ack queue: one entry, 18 bytes, fixed length (no length byte stored, no status appended). */
static dataQueue_t queue;
static uint8_t queue_buf[RF_QUEUE_DATA_ENTRY_BUFFER_SIZE(1, ECALL_ACK_BODY_BYTES, 0)] __attribute__((aligned(4)));

static uint64_t now_ms(void)
{
    return ClockP_getSystemTicks64() * ClockP_getSystemTickPeriod() / 1000u;
}

/* Each journal's flash: `ctx` points at its first sector in the region. */
static uint32_t carrier_base = CARRIER_SECTORS, counter_base = COUNTER_SECTORS;

static int flash_read(void *ctx, uint32_t s, uint32_t w, uint32_t *v)
{
    uint32_t base = *(const uint32_t *)ctx;
    return NVS_read(nvs, (base + s) * sector_size + w * 4u, v, 4) == NVS_STATUS_SUCCESS ? 0 : -1;
}

static int flash_write(void *ctx, uint32_t s, uint32_t w, uint32_t v)
{
    uint32_t base = *(const uint32_t *)ctx;
    return NVS_write(nvs, (base + s) * sector_size + w * 4u, &v, 4, NVS_WRITE_POST_VERIFY) == NVS_STATUS_SUCCESS ? 0 : -1;
}

static int flash_erase(void *ctx, uint32_t s)
{
    uint32_t base = *(const uint32_t *)ctx;
    return NVS_erase(nvs, (base + s) * sector_size, sector_size) == NVS_STATUS_SUCCESS ? 0 : -1;
}

/* The pairing record: id (4, big-endian), key (16), the dock's carrier correction (2, signed
   fractFreq steps, big-endian), CRC-16/CCITT-FALSE over all three (2). */
static bool read_pairing(uint32_t *id, uint8_t key[16], int16_t *correction)
{
    uint8_t rec[PAIRING_BYTES];
    if (NVS_read(nvs, PAIRING_SECTOR * sector_size, rec, sizeof rec) != NVS_STATUS_SUCCESS)
        return false;
    if (ecall_crc16(rec, 22) != (uint16_t)((rec[22] << 8) | rec[23]))
        return false;
    *id = ((uint32_t)rec[0] << 24) | ((uint32_t)rec[1] << 16) | ((uint32_t)rec[2] << 8) | rec[3];
    memcpy(key, rec + 4, 16);
    *correction = (int16_t)(uint16_t)((rec[20] << 8) | rec[21]);
    return true;
}

/* Post CMD_FS on the corrected word; the RF driver keeps it for every later power-up. */
static void tune(int32_t steps)
{
    uint16_t mhz, fract;
    ecall_carrier_word(steps, &mhz, &fract);
    RF_cmdFs.frequency = mhz;
    RF_cmdFs.fractFreq = fract;
    RF_runCmd(rf, (RF_Op *)&RF_cmdFs, RF_PriorityNormal, NULL, 0);
}

/* The cell voltage from the battery monitor: 3-bit integer, 8-bit fraction volts. */
static uint32_t cell_mv(void)
{
    return (AONBatMonBatteryVoltageGet() * 1000u) >> 8;
}

static void button_isr(uint_least8_t index)
{
    (void)index;
    if (GPIO_read(CONFIG_GPIO_BUTTON) == 0) {
        pressed = true;
        pressed_at_ms = now_ms();
    } else {
        released = true;
    }
    SemaphoreP_post(wake);
}

static void buzz(unsigned n)
{
    for (unsigned i = 0; i < n; i++) {
        GPIO_write(CONFIG_GPIO_BUZZ, 1);
        ClockP_usleep(BUZZ_ON_MS * 1000u);
        GPIO_write(CONFIG_GPIO_BUZZ, 0);
        ClockP_usleep(BUZZ_OFF_MS * 1000u);
    }
}

/* Transmit `body`, listen ECALL_ACK_WINDOW_MS; returns true with the 18 ack bytes if one arrived. */
static bool transmit_and_listen(uint8_t body[ECALL_BODY_BYTES], uint8_t ack[ECALL_ACK_BODY_BYTES])
{
    RFQueue_defineQueue(&queue, queue_buf, sizeof queue_buf, 1, ECALL_ACK_BODY_BYTES);
    RF_cmdPropTx.pktConf.bUseCrc = 0;
    RF_cmdPropTx.pktConf.bVarLen = 0;
    RF_cmdPropTx.pktLen = ECALL_BODY_BYTES;
    RF_cmdPropTx.pPkt = body;
    RF_cmdPropTx.startTrigger.triggerType = TRIG_NOW;
    RF_cmdPropTx.pNextOp = (rfc_radioOp_t *)&RF_cmdPropRx;
    RF_cmdPropTx.condition.rule = COND_STOP_ON_FALSE;

    RF_cmdPropRx.pktConf.bUseCrc = 0;
    RF_cmdPropRx.pktConf.bVarLen = 0;
    RF_cmdPropRx.pktConf.bRepeatOk = 0;
    RF_cmdPropRx.pktConf.bRepeatNok = 0;
    RF_cmdPropRx.maxPktLen = ECALL_ACK_BODY_BYTES;
    RF_cmdPropRx.rxConf.bIncludeHdr = 0;
    RF_cmdPropRx.rxConf.bAppendStatus = 0;
    RF_cmdPropRx.pQueue = &queue;
    RF_cmdPropRx.startTrigger.triggerType = TRIG_NOW;
    RF_cmdPropRx.endTrigger.triggerType = TRIG_REL_START;
    RF_cmdPropRx.endTime = RF_convertMsToRatTicks(ECALL_ACK_WINDOW_MS);

    RF_EventMask ev = RF_runCmd(rf, (RF_Op *)&RF_cmdPropTx, RF_PriorityNormal, NULL, RF_EventRxEntryDone);
    if (!(ev & RF_EventRxEntryDone) && ((volatile RF_Op *)&RF_cmdPropRx)->status != PROP_DONE_OK)
        return false;
    rfc_dataEntryGeneral_t *e = RFQueue_getDataEntry();
    if (e->status != DATA_ENTRY_FINISHED)
        return false;
    memcpy(ack, &e->data, ECALL_ACK_BODY_BYTES);
    return true;
}

static void halt_unpaired(void)
{
    /* No pairing: never transmit. Blink so the dock and the carer see it. */
    for (;;)
        buzz(3), ClockP_sleep(2);
}

void *mainThread(void *arg0)
{
    (void)arg0;
    NVS_init();
    NVS_Params np;
    NVS_Params_init(&np);
    nvs = NVS_open(CONFIG_NVS_COUNTER, &np);
    NVS_Attrs attrs;
    NVS_getAttrs(nvs, &attrs);
    sector_size = (uint32_t)attrs.sectorSize;

    uint32_t id;
    uint8_t key[16];
    int16_t dock_correction;
    if (!nvs || !read_pairing(&id, key, &dock_correction))
        halt_unpaired();

    ecall_counter_t counter;
    ecall_flash_t flash = { flash_read, flash_write, flash_erase, &counter_base, sector_size / 4u };
    if (ecall_counter_open(&counter, flash))
        halt_unpaired();
    ecall_carrier_store_t carrier;
    ecall_flash_t cflash = { flash_read, flash_write, flash_erase, &carrier_base, sector_size / 4u };
    if (ecall_carrier_open(&carrier, cflash, dock_correction))
        halt_unpaired();

    AONBatMonEnable();
    wake = SemaphoreP_createBinary(0);
    GPIO_setCallback(CONFIG_GPIO_BUTTON, button_isr);
    GPIO_enableInt(CONFIG_GPIO_BUTTON);

    RF_Params rp;
    RF_Params_init(&rp);
    rf = RF_open(&rf_object, &RF_prop, (RF_RadioSetup *)&RF_cmdPropRadioDivSetup, &rp);
    tune(carrier.steps);

    ecall_pendant_t p;
    ecall_pendant_init(&p, id, ecall_counter_resume(&counter), now_ms());
    ecall_pendant_set_carrier(&p, carrier.steps);
    bool cancel_armed = false;
    for (;;) {
        uint64_t t = now_ms(), next = ecall_pendant_next_wake(&p);
        uint32_t wait_ms = next > t ? (uint32_t)(next - t) : 0;
        if (cancel_armed) {
            uint64_t hold_end = pressed_at_ms + HOLD_TO_CANCEL_MS;
            uint32_t to_hold = hold_end > t ? (uint32_t)(hold_end - t) : 0;
            if (to_hold < wait_ms)
                wait_ms = to_hold;
        }
        SemaphoreP_pend(wake, wait_ms * 1000u / ClockP_getSystemTickPeriod());
        t = now_ms();
        p.cell_mv = cell_mv();

        ecall_actions_t acts = { 0 };
        if (pressed) {
            pressed = false;
            ecall_pendant_press(&p, t, &acts);
            cancel_armed = true;
        } else if (cancel_armed && released) {
            cancel_armed = false;
        } else if (cancel_armed && t >= pressed_at_ms + HOLD_TO_CANCEL_MS) {
            cancel_armed = false;
            if (p.pending && p.frame.kind == ECALL_ALARM)
                ecall_pendant_hold_cancel(&p, t, &acts);
        } else {
            ecall_pendant_tick(&p, t, &acts);
        }
        released = false;

        for (unsigned i = 0; i < acts.n; i++) {
            const ecall_action_t *a = &acts.a[i];
            if (a->kind == ECALL_ACT_BUZZ) {
                buzz(a->buzz);
            } else if (a->kind == ECALL_ACT_TX) {
                if (ecall_counter_ensure(&counter, a->frame.counter))
                    continue; /* not covered in flash: a reset could reuse it, so it stays off air */
                uint8_t body[ECALL_BODY_BYTES], ackb[ECALL_ACK_BODY_BYTES];
                ecall_frame_encode(&a->frame, key, body);
                uint32_t ap, ac;
                int16_t correction;
                if (transmit_and_listen(body, ackb) &&
                    ecall_ack_decode(ackb, sizeof ackb, key, &ap, &ac, &correction) == ECALL_FRAME_OK) {
                    ecall_actions_t done = { 0 };
                    int32_t before = p.carrier;
                    ecall_pendant_on_ack(&p, ap, ac, correction, &done);
                    for (unsigned j = 0; j < done.n; j++) {
                        if (done.a[j].kind == ECALL_ACT_RETUNE) {
                            /* Kept in flash first; if it cannot be kept, the radio stays as it was. */
                            if (ecall_carrier_keep(&carrier, done.a[j].steps) == 0)
                                tune(done.a[j].steps);
                            else
                                ecall_pendant_set_carrier(&p, before);
                        } else if (done.a[j].kind == ECALL_ACT_BUZZ) {
                            buzz(done.a[j].buzz);
                        }
                    }
                }
            }
            /* ECALL_ACT_GAVE_UP: nothing more to do on the pendant; the receiver reports it silent. */
        }
    }
}
