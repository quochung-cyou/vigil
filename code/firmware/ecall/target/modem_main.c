/*
 * The E-Call receiver modem on a CC1312R (FreeRTOS, TI drivers): the radio
 * front end of the Room Compute Unit. The glue between the radio and UART2 and
 * the tested link (ecall_link.c) and transmit guard (ecall_guard.c).
 *
 * - The radio receives continuously: fixed 17-byte packets (frame.rs's frame),
 *   the radio's own CRC and length field off, RSSI appended. A packet whose
 *   length byte and CRC-16 are right goes to the Pi as RxFrame with the
 *   modem's ms clock at its end; anything else is noise, dropped here.
 * - A TxAck from the Pi is checked by the guard (deadline, duty cycle, busy,
 *   well formed). If admitted, the receive stops, the 15 bytes go out, the
 *   receive restarts, and the Pi gets TxDone with the hour's airtime; if not,
 *   TxRefused with the reason.
 * - After reset the modem says Hello with its protocol.
 * - The carrier (ecall_carrier.h, protocol 2): after each packet the modem reads the
 *   demodulator's offset estimate DEMMAFC0 with CMD_READ_RFREG and sends RxFrameAfc
 *   (RxFrame if the read fails). The Pi's Radio message sets the carrier correction
 *   (a new CMD_FS, which TI's RF driver keeps for every power-up) and the receive
 *   filter (the PHY's own, or the wide one for pairing at the dock: a new radio setup);
 *   the modem answers RadioSet. UNVERIFIED ON HARDWARE: the register address
 *   (0x51C0 here, 0x5154 in TI's snippet), the reading's sign and noise, reading it from
 *   the RX callback, and the wide filter setting (rxBw 78).
 * - The modem's ms clock must run from the TCXO, so its packet stamps measure the
 *   receiver's own reference against the RCU's clock: modem.syscfg derives SCLK_LF (the
 *   RTC, ClockP) from the 48 MHz oscillator (SWCU185G Table 11-6, SCLK_LF_OPTION 0h), and
 *   that source needs standby blocked, which mainThread does. UNVERIFIED ON HARDWARE.
 */
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

#include <ti/devices/DeviceFamily.h>
#include DeviceFamily_constructPath(driverlib/rf_common_cmd.h)
#include DeviceFamily_constructPath(driverlib/rf_data_entry.h)
#include DeviceFamily_constructPath(driverlib/rf_prop_mailbox.h)
#include <ti/drivers/Power.h>
#include <ti/drivers/UART2.h>
#include <ti/drivers/dpl/ClockP.h>
#include <ti/drivers/dpl/HwiP.h>
#include <ti/drivers/dpl/SemaphoreP.h>
#include <ti/drivers/power/PowerCC26XX.h>
#include <ti/drivers/rf/RF.h>

#include "RFQueue.h"
#include "ti_drivers_config.h"
#include "ti_radio_config.h"

#include "../ecall_carrier.h"
#include "../ecall_frame.h"
#include "../ecall_guard.h"
#include "../ecall_link.h"

#define RX_ENTRIES 4
#define RSSI_BYTES 1

static RF_Object rf_object;
static RF_Params rf_params;
static RF_Handle rf;
static RF_CmdHandle rx_cmd;
static UART2_Handle uart;
static ecall_guard_t guard;
/* The PHY's own receive filter (SysConfig's rxBw), and the radio's setting from the Pi. */
static uint8_t phy_rx_bw;
static int16_t carrier_steps;

static dataQueue_t queue;
static uint8_t queue_buf[RF_QUEUE_DATA_ENTRY_BUFFER_SIZE(RX_ENTRIES, ECALL_BODY_BYTES, RSSI_BYTES)]
    __attribute__((aligned(4)));

/* Packets heard, handed from the radio callback to the main loop. */
typedef struct {
    uint8_t body[ECALL_BODY_BYTES];
    int8_t rssi;
    uint32_t rx_ms;
    bool has_afc;
    int8_t demmafc0;
} heard_t;
static heard_t heard[RX_ENTRIES];
static volatile uint32_t heard_in, heard_out;

/* Bytes from the Pi, handed from the UART callback to the main loop. */
#define UART_RING 256u
static uint8_t uart_ring[UART_RING];
static volatile uint32_t uart_in, uart_out;
static uint8_t uart_chunk[32];
static SemaphoreP_Handle wake;

static void on_uart(UART2_Handle h, void *buf, size_t count, void *arg, int_fast16_t status)
{
    (void)arg;
    if (status == UART2_STATUS_SUCCESS)
        for (size_t i = 0; i < count; i++)
            if (uart_in - uart_out < UART_RING)
                uart_ring[uart_in++ % UART_RING] = ((uint8_t *)buf)[i];
    SemaphoreP_post(wake);
    UART2_read(h, uart_chunk, sizeof uart_chunk, NULL);
}

static uint32_t now_ms(void)
{
    return (uint32_t)(ClockP_getSystemTicks64() * ClockP_getSystemTickPeriod() / 1000u);
}

static void send(const ecall_msg_t *m)
{
    uint8_t wire[ECALL_LINK_MAX_WIRE];
    size_t n = ecall_link_encode(m, wire);
    UART2_write(uart, wire, n, NULL);
}

/*
 * DEMMAFC0 after the packet just received (SDK 8.33.00.16 Prop RF UG §14.1: read after a
 * packet, signed, fdev / 64 per LSB). UNVERIFIED ON HARDWARE: the address (ecall_carrier.h).
 */
static bool read_demmafc0(int8_t *out)
{
    rfc_CMD_READ_RFREG_t r = { .commandNo = ECALL_CMD_READ_RFREG, .address = ECALL_DEMMAFC0_RFREG, .value = 0 };
    if (RF_runImmediateCmd(rf, (uint32_t *)&r) != RF_StatCmdDoneSuccess)
        return false;
    *out = (int8_t)(uint8_t)(r.value & 0xFFu);
    return true;
}

static void on_rx(RF_Handle h, RF_CmdHandle ch, RF_EventMask e)
{
    (void)h;
    (void)ch;
    if (!(e & RF_EventRxEntryDone))
        return;
    rfc_dataEntryGeneral_t *entry = RFQueue_getDataEntry();
    uint8_t *data = &entry->data;
    uint32_t slot = heard_in % RX_ENTRIES;
    if (heard_in - heard_out < RX_ENTRIES) {
        memcpy(heard[slot].body, data, ECALL_BODY_BYTES);
        heard[slot].rssi = (int8_t)data[ECALL_BODY_BYTES];
        heard[slot].rx_ms = now_ms();
        heard[slot].has_afc = read_demmafc0(&heard[slot].demmafc0);
        heard_in++;
    }
    RFQueue_nextEntry();
    SemaphoreP_post(wake);
}

static void start_rx(void)
{
    RF_cmdPropRx.pktConf.bUseCrc = 0;
    RF_cmdPropRx.pktConf.bVarLen = 0;
    RF_cmdPropRx.pktConf.bRepeatOk = 1;
    RF_cmdPropRx.pktConf.bRepeatNok = 1;
    RF_cmdPropRx.maxPktLen = ECALL_BODY_BYTES;
    RF_cmdPropRx.rxConf.bIncludeHdr = 0;
    RF_cmdPropRx.rxConf.bAppendRssi = 1;
    RF_cmdPropRx.rxConf.bAppendStatus = 0;
    RF_cmdPropRx.rxConf.bAutoFlushIgnored = 1;
    RF_cmdPropRx.pQueue = &queue;
    RF_cmdPropRx.startTrigger.triggerType = TRIG_NOW;
    RF_cmdPropRx.endTrigger.triggerType = TRIG_NEVER;
    rx_cmd = RF_postCmd(rf, (RF_Op *)&RF_cmdPropRx, RF_PriorityNormal, on_rx, RF_EventRxEntryDone);
}

/* A TxAck from the Pi: the guard decides; the radio sends; the Pi hears what happened. */
static void tx_ack(const ecall_msg_t *m)
{
    ecall_msg_t out;
    memset(&out, 0, sizeof out);
    out.tag = m->tag;
    int refusal = ecall_guard_admit(&guard, now_ms(), m->rx_ms, m->body, m->body_len);
    if (refusal) {
        out.type = ECALL_MSG_TX_REFUSED;
        out.reason = (uint8_t)refusal;
        send(&out);
        return;
    }
    RF_cancelCmd(rf, rx_cmd, 0);
    RF_cmdPropTx.pktConf.bUseCrc = 0;
    RF_cmdPropTx.pktConf.bVarLen = 0;
    RF_cmdPropTx.pktLen = m->body_len;
    RF_cmdPropTx.pPkt = (uint8_t *)m->body;
    RF_cmdPropTx.startTrigger.triggerType = TRIG_NOW;
    RF_cmdPropTx.pNextOp = NULL;
    RF_runCmd(rf, (RF_Op *)&RF_cmdPropTx, RF_PriorityNormal, NULL, 0);
    ecall_guard_tx_done(&guard);
    start_rx();
    out.type = ECALL_MSG_TX_DONE;
    out.duty_ms = ecall_guard_duty_ms(&guard, now_ms());
    send(&out);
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

/* A Radio message from the Pi: the receive filter (a new setup if it changes) and the carrier. */
static void radio_set(const ecall_msg_t *m)
{
    int16_t steps = m->correction;
    if (steps > ECALL_CARRIER_MAX_TOTAL)
        steps = ECALL_CARRIER_MAX_TOTAL;
    if (steps < -ECALL_CARRIER_MAX_TOTAL)
        steps = -ECALL_CARRIER_MAX_TOTAL;
    uint8_t rx_bw = m->rx_bw ? m->rx_bw : phy_rx_bw;
    RF_cancelCmd(rf, rx_cmd, 0);
    if (rx_bw != RF_cmdPropRadioDivSetup.rxBw) {
        RF_close(rf);
        RF_cmdPropRadioDivSetup.rxBw = rx_bw;
        rf = RF_open(&rf_object, &RF_prop, (RF_RadioSetup *)&RF_cmdPropRadioDivSetup, &rf_params);
    }
    carrier_steps = steps;
    tune(steps);
    start_rx();
    ecall_msg_t out;
    memset(&out, 0, sizeof out);
    out.type = ECALL_MSG_RADIO_SET;
    out.correction = carrier_steps;
    out.rx_bw = RF_cmdPropRadioDivSetup.rxBw == phy_rx_bw ? 0 : RF_cmdPropRadioDivSetup.rxBw;
    send(&out);
}

void *mainThread(void *arg0)
{
    (void)arg0;
    wake = SemaphoreP_createBinary(0);
    UART2_Params up;
    UART2_Params_init(&up);
    up.baudRate = 115200;
    up.dataLength = UART2_DataLen_8;
    up.parityType = UART2_Parity_NONE;
    up.stopBits = UART2_StopBits_1;
    up.readMode = UART2_Mode_CALLBACK;
    up.readReturnMode = UART2_ReadReturnMode_PARTIAL;
    up.readCallback = on_uart;
    up.writeMode = UART2_Mode_BLOCKING;
    uart = UART2_open(CONFIG_UART2_PI, &up);
    if (!uart)
        for (;;) {
        }

    /* SCLK_LF is derived from the 48 MHz oscillator (modem.syscfg): no standby (SWCU185G Table 11-6). */
    Power_setConstraint(PowerCC26XX_DISALLOW_STANDBY);
    ecall_guard_init(&guard);
    RFQueue_defineQueue(&queue, queue_buf, sizeof queue_buf, RX_ENTRIES, ECALL_BODY_BYTES + RSSI_BYTES);
    RF_Params_init(&rf_params);
    phy_rx_bw = RF_cmdPropRadioDivSetup.rxBw;
    rf = RF_open(&rf_object, &RF_prop, (RF_RadioSetup *)&RF_cmdPropRadioDivSetup, &rf_params);
    /* Uncorrected until the Pi's Radio message, which follows its answer to Hello. */
    tune(0);
    start_rx();

    ecall_msg_t hello;
    memset(&hello, 0, sizeof hello);
    hello.type = ECALL_MSG_HELLO;
    hello.protocol = ECALL_LINK_PROTOCOL;
    send(&hello);

    ecall_deframer_t d;
    ecall_deframer_init(&d);
    UART2_read(uart, uart_chunk, sizeof uart_chunk, NULL);
    for (;;) {
        SemaphoreP_pend(wake, SemaphoreP_WAIT_FOREVER);
        while (heard_out != heard_in) {
            heard_t *h = &heard[heard_out % RX_ENTRIES];
            /* Noise and other systems' packets: only a frame whose length byte and CRC agree goes on. */
            if (h->body[0] == ECALL_BODY_BYTES - 3 &&
                ecall_crc16(h->body, ECALL_BODY_BYTES - 2) ==
                    (uint16_t)((h->body[ECALL_BODY_BYTES - 2] << 8) | h->body[ECALL_BODY_BYTES - 1])) {
                ecall_msg_t m;
                memset(&m, 0, sizeof m);
                m.type = h->has_afc ? ECALL_MSG_RX_FRAME_AFC : ECALL_MSG_RX_FRAME;
                m.rx_ms = h->rx_ms;
                m.rssi_dbm = h->rssi;
                m.demmafc0 = h->demmafc0;
                m.body_len = ECALL_BODY_BYTES;
                memcpy(m.body, h->body, ECALL_BODY_BYTES);
                send(&m);
            }
            uintptr_t key = HwiP_disable();
            heard_out++;
            HwiP_restore(key);
        }
        while (uart_out != uart_in) {
            uint8_t b = uart_ring[uart_out % UART_RING];
            uintptr_t key = HwiP_disable();
            uart_out++;
            HwiP_restore(key);
            ecall_msg_t m;
            if (ecall_deframer_push(&d, b, &m) == 1) {
                if (m.type == ECALL_MSG_TX_ACK)
                    tx_ack(&m);
                else if (m.type == ECALL_MSG_RADIO)
                    radio_set(&m);
            }
        }
    }
}
