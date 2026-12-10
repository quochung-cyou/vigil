/*
 * Host tests of the E-Call firmware's portable code.
 *
 *   test_ecall VECTORS_DIR
 *
 * Replays every line of the vectors vigil-ecall writes (frames.txt,
 * pendant.txt, modem.txt: see vigil_ecall::vectors), then unit-tests the
 * modem's transmit guard and the deframer's error paths. Exit 0 when all pass.
 * Built for the host by build.sh, and for a Cortex-M4 (QEMU mps2-an386,
 * semihosting) by build.sh --target.
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "../ecall_aes.h"
#include "../ecall_carrier.h"
#include "../ecall_ccm.h"
#include "../ecall_counter.h"
#include "../ecall_frame.h"
#include "../ecall_guard.h"
#include "../ecall_link.h"
#include "../ecall_pendant.h"

static int fails, checks;

#define EXPECT(cond, ...)                                                                                              \
    do {                                                                                                               \
        checks++;                                                                                                      \
        if (!(cond)) {                                                                                                 \
            fails++;                                                                                                   \
            printf("FAIL %s:%d: ", __FILE__, __LINE__);                                                                \
            printf(__VA_ARGS__);                                                                                       \
            printf("\n");                                                                                              \
        }                                                                                                              \
    } while (0)

/* "-" is the empty string. Returns the byte count, or -1 on a malformed field. */
static int unhex(const char *s, uint8_t *out, size_t cap)
{
    if (strcmp(s, "-") == 0)
        return 0;
    size_t n = strlen(s);
    if (n % 2 || n / 2 > cap)
        return -1;
    for (size_t i = 0; i < n / 2; i++) {
        unsigned v;
        if (sscanf(s + 2 * i, "%2x", &v) != 1)
            return -1;
        out[i] = (uint8_t)v;
    }
    return (int)(n / 2);
}

#define MAX_FIELDS 8
#define LINE 1024

/* Split a line into space-separated fields (in place); unused slots are "". */
static int fields(char *line, char *f[MAX_FIELDS])
{
    static char empty[] = "";
    for (int i = 0; i < MAX_FIELDS; i++)
        f[i] = empty;
    int n = 0;
    for (char *t = strtok(line, " \r\n"); t && n < MAX_FIELDS; t = strtok(NULL, " \r\n"))
        f[n++] = t;
    return n;
}

static FILE *open_vectors(const char *dir, const char *name)
{
    char path[512];
    snprintf(path, sizeof path, "%s/%s", dir, name);
    FILE *fp = fopen(path, "r");
    if (!fp) {
        printf("FAIL cannot open %s\n", path);
        fails++;
    }
    return fp;
}

static int bad_code(const char *s)
{
    if (!strcmp(s, "length"))
        return ECALL_FRAME_LENGTH;
    if (!strcmp(s, "crc"))
        return ECALL_FRAME_CRC;
    if (!strcmp(s, "mic"))
        return ECALL_FRAME_MIC;
    if (!strcmp(s, "kind"))
        return ECALL_FRAME_KIND;
    if (!strcmp(s, "version"))
        return ECALL_FRAME_VERSION;
    return -1;
}

static void test_frames(const char *dir)
{
    FILE *fp = open_vectors(dir, "frames.txt");
    if (!fp)
        return;
    char line[LINE];
    int lines = 0;
    while (fgets(line, sizeof line, fp)) {
        if (line[0] == '#' || line[0] == '\n')
            continue;
        char *f[MAX_FIELDS];
        int n = fields(line, f);
        if (n == 0)
            continue;
        uint8_t a[64], b[64], c[64], d[64];
        lines++;
        if (!strcmp(f[0], "crc16") && n == 3) {
            int len = unhex(f[1], a, sizeof a);
            unsigned want;
            sscanf(f[2], "%x", &want);
            EXPECT(len >= 0 && ecall_crc16(a, (size_t)len) == want, "crc16 %s", f[1]);
        } else if (!strcmp(f[0], "aes") && n == 4) {
            unhex(f[1], a, 16);
            unhex(f[2], b, 16);
            unhex(f[3], c, 16);
            ecall_aes128_t ctx;
            ecall_aes128_init(&ctx, a);
            ecall_aes128_encrypt(&ctx, b);
            EXPECT(memcmp(b, c, 16) == 0, "aes key %s", f[1]);
        } else if (!strcmp(f[0], "ccm") && n == 5) {
            unhex(f[1], a, 16);
            unhex(f[2], b, 13);
            int al = unhex(f[3], c, sizeof c);
            unhex(f[4], d, 4);
            uint8_t t[4];
            ecall_ccm_tag(a, b, c, (size_t)al, t);
            EXPECT(al >= 0 && memcmp(t, d, 4) == 0, "ccm aad %d bytes", al);
        } else if (!strcmp(f[0], "frame") && n == 7) {
            unhex(f[1], a, 16);
            ecall_frame_t fr = { (uint32_t)strtoul(f[2], NULL, 10), (uint32_t)strtoul(f[3], NULL, 10),
                                 (uint8_t)atoi(f[4]), (uint8_t)atoi(f[5]) };
            int bl = unhex(f[6], b, sizeof b);
            uint8_t enc[ECALL_BODY_BYTES];
            ecall_frame_encode(&fr, a, enc);
            EXPECT(bl == ECALL_BODY_BYTES && memcmp(enc, b, ECALL_BODY_BYTES) == 0, "frame encode %s", f[6]);
            ecall_frame_t got;
            EXPECT(ecall_frame_decode(b, (size_t)bl, a, &got) == ECALL_FRAME_OK && got.pendant == fr.pendant &&
                       got.counter == fr.counter && got.kind == fr.kind && got.battery == fr.battery,
                   "frame decode %s", f[6]);
        } else if (!strcmp(f[0], "ack") && n == 6) {
            unhex(f[1], a, 16);
            uint32_t p = (uint32_t)strtoul(f[2], NULL, 10), cn = (uint32_t)strtoul(f[3], NULL, 10);
            int16_t corr = (int16_t)atoi(f[4]);
            int bl = unhex(f[5], b, sizeof b);
            uint8_t enc[ECALL_ACK_BODY_BYTES];
            ecall_ack_encode(p, cn, corr, a, enc);
            EXPECT(bl == ECALL_ACK_BODY_BYTES && memcmp(enc, b, ECALL_ACK_BODY_BYTES) == 0, "ack encode %s", f[5]);
            uint32_t gp = 0, gc = 0;
            int16_t gcorr = 0;
            EXPECT(ecall_ack_decode(b, (size_t)bl, a, &gp, &gc, &gcorr) == ECALL_FRAME_OK && gp == p && gc == cn &&
                       gcorr == corr,
                   "ack decode %s", f[5]);
        } else if (!strcmp(f[0], "bad") && n == 5) {
            unhex(f[2], a, 16);
            int bl = unhex(f[3], b, sizeof b);
            int want = bad_code(f[4]);
            int got;
            if (!strcmp(f[1], "frame")) {
                ecall_frame_t fr;
                got = ecall_frame_decode(b, (size_t)bl, a, &fr);
            } else {
                uint32_t p, cn;
                int16_t corr;
                got = ecall_ack_decode(b, (size_t)bl, a, &p, &cn, &corr);
            }
            EXPECT(got == want, "bad %s %s: got %d, want %s", f[1], f[3], got, f[4]);
        } else {
            EXPECT(0, "frames.txt: unknown line %s", f[0]);
        }
    }
    fclose(fp);
    EXPECT(lines > 50, "frames.txt has %d records", lines);
}

/* The pendant's outputs for one input, as the vector file writes them. */
static int render(const ecall_actions_t *acts, const ecall_pendant_t *p, char out[][64])
{
    int n = 0;
    for (unsigned i = 0; i < acts->n; i++) {
        const ecall_action_t *a = &acts->a[i];
        if (a->kind == ECALL_ACT_BUZZ)
            snprintf(out[n++], 64, "buzz %u", a->buzz);
        else if (a->kind == ECALL_ACT_RETUNE)
            snprintf(out[n++], 64, "retune %ld", (long)a->steps);
        else if (a->kind == ECALL_ACT_TX)
            snprintf(out[n++], 64, "tx %lu %u %u", (unsigned long)a->frame.counter, a->frame.kind, a->frame.battery);
        else
            snprintf(out[n++], 64, "gaveup %lu", (unsigned long)a->frame.counter);
    }
    snprintf(out[n++], 64, "next %llu", (unsigned long long)ecall_pendant_next_wake(p));
    return n;
}

static void test_pendant(const char *dir)
{
    FILE *fp = open_vectors(dir, "pendant.txt");
    if (!fp)
        return;
    char line[LINE], got[ECALL_MAX_ACTIONS + 1][64];
    int ngot = 0, used = 0, inputs = 0, runs = 0;
    ecall_pendant_t p;
    while (fgets(line, sizeof line, fp)) {
        if (line[0] == '#' || line[0] == '\n')
            continue;
        line[strcspn(line, "\r\n")] = 0;
        if (line[0] == '>') {
            EXPECT(used < ngot && strcmp(got[used], line + 2) == 0, "pendant: want \"%s\", got \"%s\"", line + 2,
                   used < ngot ? got[used] : "(nothing)");
            used++;
            continue;
        }
        EXPECT(used == ngot, "pendant: %d unexpected outputs before \"%s\"", ngot - used, line);
        char *f[MAX_FIELDS];
        int n = fields(line, f);
        if (n == 0)
            continue;
        ecall_actions_t acts = { 0 };
        if (!strcmp(f[0], "pendant") && n == 6) {
            ecall_pendant_init(&p, (uint32_t)strtoul(f[1], NULL, 10), (uint32_t)strtoul(f[2], NULL, 10),
                               strtoull(f[3], NULL, 10));
            p.cell_mv = (uint32_t)strtoul(f[4], NULL, 10);
            ecall_pendant_set_carrier(&p, (int32_t)strtol(f[5], NULL, 10));
            ngot = used = 0;
            runs++;
            continue;
        }
        if (!strcmp(f[0], "end")) {
            ngot = used = 0;
            continue;
        }
        uint64_t v = strtoull(f[1], NULL, 10);
        if (!strcmp(f[0], "press"))
            ecall_pendant_press(&p, v, &acts);
        else if (!strcmp(f[0], "cancel"))
            ecall_pendant_hold_cancel(&p, v, &acts);
        else if (!strcmp(f[0], "tick"))
            ecall_pendant_tick(&p, v, &acts);
        else if (!strcmp(f[0], "ack") && n == 4)
            ecall_pendant_on_ack(&p, (uint32_t)v, (uint32_t)strtoul(f[2], NULL, 10), (int16_t)atoi(f[3]), &acts);
        else
            EXPECT(0, "pendant.txt: unknown input %s", f[0]);
        ngot = render(&acts, &p, got);
        used = 0;
        inputs++;
    }
    fclose(fp);
    EXPECT(runs == 3 && inputs > 100, "pendant.txt: %d runs, %d inputs", runs, inputs);
}

static int msg_eq(const ecall_msg_t *a, const ecall_msg_t *b)
{
    return a->type == b->type && a->protocol == b->protocol && a->tag == b->tag && a->reason == b->reason &&
           a->rssi_dbm == b->rssi_dbm && a->rx_ms == b->rx_ms && a->duty_ms == b->duty_ms &&
           a->body_len == b->body_len && memcmp(a->body, b->body, a->body_len) == 0 &&
           a->demmafc0 == b->demmafc0 && a->correction == b->correction && a->rx_bw == b->rx_bw;
}

static void test_modem(const char *dir)
{
    FILE *fp = open_vectors(dir, "modem.txt");
    if (!fp)
        return;
    char line[LINE];
    int records = 0;
    while (fgets(line, sizeof line, fp)) {
        if (line[0] == '#' || line[0] == '\n')
            continue;
        char *f[MAX_FIELDS];
        int n = fields(line, f);
        if (n == 0)
            continue;
        ecall_msg_t m;
        memset(&m, 0, sizeof m);
        const char *wire_hex = f[n - 1];
        if (!strcmp(f[0], "hello")) {
            m.type = ECALL_MSG_HELLO;
            m.protocol = (uint8_t)atoi(f[1]);
        } else if (!strcmp(f[0], "rxframe")) {
            m.type = ECALL_MSG_RX_FRAME;
            m.rx_ms = (uint32_t)strtoul(f[1], NULL, 10);
            m.rssi_dbm = (int8_t)atoi(f[2]);
            m.body_len = (uint8_t)unhex(f[3], m.body, sizeof m.body);
        } else if (!strcmp(f[0], "txack")) {
            m.type = ECALL_MSG_TX_ACK;
            m.tag = (uint8_t)atoi(f[1]);
            m.rx_ms = (uint32_t)strtoul(f[2], NULL, 10);
            m.body_len = (uint8_t)unhex(f[3], m.body, sizeof m.body);
        } else if (!strcmp(f[0], "txdone")) {
            m.type = ECALL_MSG_TX_DONE;
            m.tag = (uint8_t)atoi(f[1]);
            m.duty_ms = (uint32_t)strtoul(f[2], NULL, 10);
        } else if (!strcmp(f[0], "txrefused")) {
            m.type = ECALL_MSG_TX_REFUSED;
            m.tag = (uint8_t)atoi(f[1]);
            m.reason = (uint8_t)atoi(f[2]);
        } else if (!strcmp(f[0], "rxframeafc")) {
            m.type = ECALL_MSG_RX_FRAME_AFC;
            m.rx_ms = (uint32_t)strtoul(f[1], NULL, 10);
            m.rssi_dbm = (int8_t)atoi(f[2]);
            m.demmafc0 = (int8_t)atoi(f[3]);
            m.body_len = (uint8_t)unhex(f[4], m.body, sizeof m.body);
        } else if (!strcmp(f[0], "radio") || !strcmp(f[0], "radioset")) {
            m.type = !strcmp(f[0], "radio") ? ECALL_MSG_RADIO : ECALL_MSG_RADIO_SET;
            m.correction = (int16_t)atoi(f[1]);
            m.rx_bw = (uint8_t)atoi(f[2]);
        } else {
            EXPECT(0, "modem.txt: unknown line %s", f[0]);
            continue;
        }
        records++;
        uint8_t want[ECALL_LINK_MAX_WIRE], wire[ECALL_LINK_MAX_WIRE];
        int wl = unhex(wire_hex, want, sizeof want);
        size_t el = ecall_link_encode(&m, wire);
        EXPECT(wl == (int)el && memcmp(wire, want, el) == 0, "%s encode", f[0]);
        ecall_deframer_t d;
        ecall_deframer_init(&d);
        ecall_msg_t got;
        int done = 0;
        for (int i = 0; i < wl; i++) {
            int r = ecall_deframer_push(&d, want[i], &got);
            EXPECT(r >= 0, "%s deframe error %d", f[0], r);
            done += r == 1;
        }
        EXPECT(done == 1 && msg_eq(&got, &m), "%s decode", f[0]);
    }
    fclose(fp);
    EXPECT(records == 20, "modem.txt has %d records", records);
}

/* vectors/radio.txt: the synthesiser word for a correction, and the pendant's clamp. */
static void test_radio(const char *dir)
{
    FILE *fp = open_vectors(dir, "radio.txt");
    if (!fp)
        return;
    char line[LINE];
    int words = 0, applies = 0;
    while (fgets(line, sizeof line, fp)) {
        if (line[0] == '#' || line[0] == '\n')
            continue;
        char *f[MAX_FIELDS];
        int n = fields(line, f);
        if (!strcmp(f[0], "word") && n == 4) {
            uint16_t mhz, fract;
            ecall_carrier_word((int32_t)strtol(f[1], NULL, 10), &mhz, &fract);
            EXPECT(mhz == (uint16_t)atoi(f[2]) && fract == (uint16_t)atoi(f[3]), "word %s: %u %u", f[1], mhz, fract);
            words++;
        } else if (!strcmp(f[0], "apply") && n == 4) {
            int32_t got = ecall_carrier_apply((int32_t)strtol(f[1], NULL, 10), (int16_t)atoi(f[2]));
            EXPECT(got == (int32_t)strtol(f[3], NULL, 10), "apply %s %s: %ld", f[1], f[2], (long)got);
            applies++;
        } else {
            EXPECT(0, "radio.txt: unknown line %s", f[0]);
        }
    }
    fclose(fp);
    EXPECT(words == 12 && applies == 63, "radio.txt: %d words, %d applies", words, applies);
}

static void test_deframer_errors(void)
{
    ecall_msg_t ok = { 0 }, got;
    ok.type = ECALL_MSG_TX_DONE;
    ok.tag = 1;
    ok.duty_ms = 5;
    uint8_t good[ECALL_LINK_MAX_WIRE], bad[ECALL_LINK_MAX_WIRE];
    size_t gl = ecall_link_encode(&ok, good);
    memcpy(bad, good, gl);
    bad[3] ^= 0x01;
    uint8_t wire[256];
    size_t n = 0;
    wire[n++] = 0x11;
    wire[n++] = 0x22;
    memcpy(wire + n, bad, gl);
    n += gl;
    wire[n++] = ECALL_SLIP_ESC;
    wire[n++] = 0x00;
    wire[n++] = ECALL_SLIP_END;
    memcpy(wire + n, good, gl);
    n += gl;
    int results[8], nr = 0;
    ecall_deframer_t d;
    ecall_deframer_init(&d);
    for (size_t i = 0; i < n; i++) {
        int r = ecall_deframer_push(&d, wire[i], &got);
        if (r != 0 && nr < 8)
            results[nr++] = r;
    }
    EXPECT(nr == 4 && results[0] == ECALL_LINK_LENGTH && results[1] == ECALL_LINK_CRC &&
               results[2] == ECALL_LINK_BAD_ESCAPE && results[3] == 1 && msg_eq(&got, &ok),
           "noise, a bad CRC and a bad escape are dropped, the next frame decodes");
    ecall_deframer_init(&d);
    int last = 0;
    for (int i = 0; i < ECALL_LINK_MAX_MESSAGE + 10; i++)
        ecall_deframer_push(&d, 0x01, &got);
    last = ecall_deframer_push(&d, ECALL_SLIP_END, &got);
    EXPECT(last == ECALL_LINK_TOO_LONG, "an endless frame is cut off (%d)", last);
}

static void ack_body(uint8_t out[ECALL_ACK_BODY_BYTES])
{
    static const uint8_t key[16] = "pendant-key-0001";
    ecall_ack_encode(0x01010001u, 42, -27, key, out);
}

static void test_guard(void)
{
    ecall_guard_t g;
    uint8_t ack[ECALL_ACK_BODY_BYTES];
    ack_body(ack);
    /* 26 bytes on air at 9.6 kbps: 21.67 ms. */
    EXPECT(ecall_airtime_us(ECALL_ACK_BODY_BYTES) == 21667, "ack airtime %lu us",
           (unsigned long)ecall_airtime_us(ECALL_ACK_BODY_BYTES));

    ecall_guard_init(&g);
    EXPECT(ecall_guard_admit(&g, 1020, 1000, ack, sizeof ack) == 0, "20 ms after the frame: in time");
    EXPECT(ecall_guard_admit(&g, 1030, 1025, ack, sizeof ack) == ECALL_REFUSE_BUSY, "one transmission at a time");
    ecall_guard_tx_done(&g);
    EXPECT(ecall_guard_admit(&g, 2021, 2000, ack, sizeof ack) == ECALL_REFUSE_LATE, "21 ms: too late");
    EXPECT(ecall_guard_admit(&g, 2000, 2010, ack, sizeof ack) == ECALL_REFUSE_LATE, "a receive time in the future");
    uint8_t wrong[ECALL_ACK_BODY_BYTES];
    memcpy(wrong, ack, sizeof ack);
    wrong[0] = 13;
    EXPECT(ecall_guard_admit(&g, 3000, 3000, wrong, sizeof wrong) == ECALL_REFUSE_MALFORMED, "length byte disagrees");
    memcpy(wrong, ack, sizeof ack);
    wrong[14] ^= 1;
    EXPECT(ecall_guard_admit(&g, 3000, 3000, wrong, sizeof wrong) == ECALL_REFUSE_MALFORMED, "CRC disagrees");
    EXPECT(ecall_guard_admit(&g, 3000, 3000, ack, 2) == ECALL_REFUSE_MALFORMED, "too short");

    /* The duty cycle: 166 acks fit in an hour (166 x 21.667 ms = 3.597 s), the 167th does not. */
    ecall_guard_init(&g);
    uint32_t t0 = 0xFFFFFFFFu - 1000000u; /* the modem's clock wraps during the test */
    int admitted = 0, refused_at = -1;
    for (int i = 0; i < 200; i++) {
        uint32_t t = t0 + (uint32_t)i * 1000u;
        int r = ecall_guard_admit(&g, t, t, ack, sizeof ack);
        if (r == 0) {
            admitted++;
            ecall_guard_tx_done(&g);
        } else if (refused_at < 0) {
            refused_at = i;
            EXPECT(r == ECALL_REFUSE_DUTY_CYCLE, "refused for the duty cycle (%d)", r);
        }
    }
    EXPECT(admitted == 166 && refused_at == 166, "166 acks an hour (admitted %d, first refusal %d)", admitted,
           refused_at);
    EXPECT(ecall_guard_duty_ms(&g, t0 + 199000u) == 3597, "duty %lu ms",
           (unsigned long)ecall_guard_duty_ms(&g, t0 + 199000u));
    /* An hour after the first, its airtime is free again: exactly one more fits. */
    uint32_t later = t0 + ECALL_DUTY_WINDOW_MS;
    EXPECT(ecall_guard_admit(&g, later, later, ack, sizeof ack) == 0, "the oldest has left the window");
    ecall_guard_tx_done(&g);
    EXPECT(ecall_guard_admit(&g, later + 1, later + 1, ack, sizeof ack) == ECALL_REFUSE_DUTY_CYCLE,
           "but only the one");
}

/* NOR flash in RAM: a word can be written only while erased; a fault can be injected after N operations. */
#define FAKE_WORDS 4
typedef struct {
    uint32_t w[2][FAKE_WORDS];
    int ops_left; /* -1: no fault */
    int writes;
} fake_flash_t;

static int fake_tick(fake_flash_t *f)
{
    if (f->ops_left == 0)
        return -1; /* the power is gone */
    if (f->ops_left > 0)
        f->ops_left--;
    return 0;
}

static int fake_read(void *ctx, uint32_t s, uint32_t w, uint32_t *v)
{
    *v = ((fake_flash_t *)ctx)->w[s][w];
    return 0;
}

static int fake_write(void *ctx, uint32_t s, uint32_t w, uint32_t v)
{
    fake_flash_t *f = ctx;
    if (fake_tick(f))
        return -1;
    if (f->w[s][w] != ECALL_FLASH_ERASED)
        return -2; /* NOR: only an erased word can be written */
    f->w[s][w] = v;
    f->writes++;
    return 0;
}

static int fake_erase(void *ctx, uint32_t s)
{
    fake_flash_t *f = ctx;
    if (fake_tick(f))
        return -1;
    for (int i = 0; i < FAKE_WORDS; i++)
        f->w[s][i] = ECALL_FLASH_ERASED;
    return 0;
}

static ecall_flash_t fake(fake_flash_t *f)
{
    ecall_flash_t fl = { fake_read, fake_write, fake_erase, f, FAKE_WORDS };
    return fl;
}

static void test_counter(void)
{
    /* Without faults: 2000 frames (31 blocks, the sectors turned many times), few writes. */
    fake_flash_t f;
    memset(f.w, 0xFF, sizeof f.w);
    f.ops_left = -1;
    f.writes = 0;
    ecall_counter_t c;
    EXPECT(ecall_counter_open(&c, fake(&f)) == 0 && ecall_counter_resume(&c) == 0, "a new pendant starts at 0");
    for (uint32_t k = 1; k <= 2000; k++)
        if (ecall_counter_ensure(&c, k)) {
            EXPECT(0, "ensure %lu failed", (unsigned long)k);
            break;
        }
    EXPECT(f.writes == 32, "one write per 64 frames (%d)", f.writes);
    ecall_counter_t again;
    ecall_counter_open(&again, fake(&f));
    EXPECT(ecall_counter_resume(&again) >= 2000 && ecall_counter_resume(&again) < 2000 + ECALL_COUNTER_BLOCK,
           "resume past the last frame, within one block (%lu)", (unsigned long)ecall_counter_resume(&again));

    /* A power loss after every possible flash operation: no counter that was cleared to go on
       air is ever below the resume point, and the journal keeps working after the reboot. */
    int bad = 0;
    for (int crash_after = 0; crash_after < 60; crash_after++) {
        memset(f.w, 0xFF, sizeof f.w);
        f.ops_left = -1;
        uint32_t frame = 0, sent_max = 0;
        ecall_counter_open(&c, fake(&f));
        /* Run up to the crash... */
        f.ops_left = crash_after;
        for (int k = 0; k < 600; k++) {
            if (ecall_counter_ensure(&c, frame + 1))
                break;
            frame++;
            sent_max = frame;
        }
        /* ...reboot, and carry on. */
        f.ops_left = -1;
        if (ecall_counter_open(&c, fake(&f))) {
            bad++;
            continue;
        }
        uint32_t resume = ecall_counter_resume(&c);
        if (resume < sent_max)
            bad++;
        for (uint32_t k = resume + 1; k < resume + 300; k++)
            if (ecall_counter_ensure(&c, k)) {
                bad++;
                break;
            }
    }
    EXPECT(bad == 0, "power loss at any flash operation never reuses a counter (%d bad)", bad);
}

/* The carrier correction in flash: the dock's until the first change, then the last one kept;
   a power loss at any flash operation leaves the one being kept or the one before, never another. */
static void test_carrier_store(void)
{
    fake_flash_t f;
    memset(f.w, 0xFF, sizeof f.w);
    f.ops_left = -1;
    f.writes = 0;
    ecall_carrier_store_t s;
    EXPECT(ecall_carrier_open(&s, fake(&f), -114) == 0 && s.steps == -114, "a fresh journal holds the dock's correction");
    int32_t kept[] = { -120, -126, -126 + 32, 455, -456, -1, 0, 7, 8, 9, 10, 11 };
    for (unsigned i = 0; i < sizeof kept / sizeof kept[0]; i++)
        EXPECT(ecall_carrier_keep(&s, kept[i]) == 0 && s.steps == kept[i], "keep %ld", (long)kept[i]);
    ecall_carrier_store_t again;
    EXPECT(ecall_carrier_open(&again, fake(&f), -114) == 0 && again.steps == 11, "after a reset: the last kept (%ld)",
           (long)again.steps);
    int bad = 0;
    for (int crash_after = 0; crash_after < 40; crash_after++) {
        memset(f.w, 0xFF, sizeof f.w);
        f.ops_left = -1;
        ecall_carrier_open(&s, fake(&f), 50);
        f.ops_left = crash_after;
        int32_t last_ok = 50, trying = 50;
        for (int32_t k = 1; k <= 20; k++) {
            trying = 50 - k;
            if (ecall_carrier_keep(&s, trying))
                break;
            last_ok = trying;
        }
        f.ops_left = -1;
        if (ecall_carrier_open(&s, fake(&f), 50)) {
            bad++;
            continue;
        }
        if (s.steps != last_ok && s.steps != trying)
            bad++;
        if (ecall_carrier_keep(&s, 3) || s.steps != 3)
            bad++;
    }
    EXPECT(bad == 0, "power loss at any flash operation keeps one of the two corrections (%d bad)", bad);
    /* The sequence is 16 bits: a spent journal refuses rather than wraps. */
    s.journal.limit = 0xFFFEu << 16;
    EXPECT(ecall_carrier_keep(&s, 1) == -2, "a spent sequence is refused");
}

int main(int argc, char **argv)
{
    if (argc != 2) {
        printf("usage: test_ecall VECTORS_DIR\n");
        return 2;
    }
    test_frames(argv[1]);
    test_pendant(argv[1]);
    test_modem(argv[1]);
    test_radio(argv[1]);
    test_deframer_errors();
    test_guard();
    test_counter();
    test_carrier_store();
    printf("%s: %d checks, %d failed\n", fails ? "FAIL" : "ok", checks, fails);
    return fails ? 1 : 0;
}
