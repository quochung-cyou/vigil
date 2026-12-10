/*
 * IR illuminator resource manager (PLAN section 16: "Drivers as resource
 * managers: /dev/radar0, /dev/lidar0, /dev/irled, /dev/base").
 *
 * Two channels, each strobed in step with its own camera's exposure:
 *   /dev/irled/ceiling   the room node's 4 x ams OSRAM SFH 4715AS (850 nm), for the ceiling camera
 *   /dev/irled/head      the robot head's 850 nm LED (added by HARDWARE so night video near the
 *                        floor is not dark), for the head camera; it runs on the robot's board
 * Both channels use the SFH 4715AS ratings in irled_policy.h. If HARDWARE chooses a different
 * part for the head, its datasheet limits go into a second rating table here [D].
 *
 * Interface, per channel path:
 *   devctl(DCMD_IRLED_FRAME, irled_request_t)  -> irled_pulse_t   arm the pulse for the next frame
 *   devctl(DCMD_IRLED_STATUS, irled_counters_t)                    counters
 *   write("pulse <mA> <exposure_us> <readout_us> <period_us>\n")   the same from a shell
 *   write("off\n")                                                 stop
 *   read()                                                         one status line
 *
 * Every request goes through irled_plan() (irled_policy.c): no caller can drive an LED outside
 * its datasheet ratings. The camera service of each camera is to send DCMD_IRLED_FRAME with
 * that frame's exposure and rolling-shutter readout time (vigil-camd does not send it yet).
 *
 * Output: on the boards, each strobe is a GPIO (Pi 5: through RP1, register map in
 * reference/datasheets/raspberrypi/rp1-peripherals.pdf; board bring-up, not built here, so this
 * driver drives no GPIO yet). With -s, every armed pulse is published to the shared-memory object
 * /vigil-irled-<channel>, for a simulation bridge to light the scene in vigil-optics (PLAN 16:
 * "simulated-data resource managers that keep the same paths and messages"). No such bridge
 * exists yet: vigil-optics does not read it.
 *
 * usage: irled [-s] [-c ceiling|head]...   (default: both channels; QNX only; build with build.sh)
 */
#include <errno.h>
#include <fcntl.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/iofunc.h>
#include <sys/dispatch.h>
#include <sys/mman.h>
#include <devctl.h>
#include "irled_policy.h"

#define DCMD_IRLED_FRAME __DIOTF(_DCMD_MISC, 0x51, irled_request_t)
#define DCMD_IRLED_STATUS __DIOF(_DCMD_MISC, 0x52, irled_counters_t)

typedef struct {
    uint64_t armed;
    uint64_t refused;
    uint32_t last_status;
    irled_pulse_t last;
} irled_counters_t;

typedef struct {
    iofunc_attr_t attr; /* first: handlers find the channel from the OCB's attribute */
    const char *name;
    irled_counters_t counters;
    irled_pulse_t *shm;
    int enabled;
    int attached;
} channel_t;

static channel_t channels[] = {
    { .name = "ceiling", .enabled = 1 },
    { .name = "head", .enabled = 1 },
};
#define NCHANNELS (sizeof channels / sizeof channels[0])

static channel_t *channel_of(RESMGR_OCB_T *ocb)
{
    return (channel_t *)((char *)ocb->attr - offsetof(channel_t, attr));
}

static int arm(channel_t *ch, const irled_request_t *req, irled_pulse_t *out)
{
    irled_status_t s = irled_plan(req, out);
    ch->counters.last_status = (uint32_t)s;
    if (s != IRLED_OK || !ch->enabled) {
        ch->counters.refused++;
        return s == IRLED_OK ? EPERM : EINVAL;
    }
    ch->counters.armed++;
    ch->counters.last = *out;
    if (ch->shm)
        *ch->shm = *out; /* simulation bridge */
    return EOK;
}

static int io_devctl(resmgr_context_t *ctp, io_devctl_t *msg, RESMGR_OCB_T *ocb)
{
    int status = iofunc_devctl_default(ctp, msg, ocb);
    if (status != _RESMGR_DEFAULT)
        return status;
    channel_t *ch = channel_of(ocb);
    void *data = _DEVCTL_DATA(msg->i);
    int nbytes = 0;
    switch (msg->i.dcmd) {
    case DCMD_IRLED_FRAME: {
        irled_request_t req;
        memcpy(&req, data, sizeof req);
        irled_pulse_t out = {0};
        int r = arm(ch, &req, &out);
        if (r != EOK)
            return r;
        memcpy(data, &out, sizeof out);
        nbytes = sizeof out;
        break;
    }
    case DCMD_IRLED_STATUS:
        memcpy(data, &ch->counters, sizeof ch->counters);
        nbytes = sizeof ch->counters;
        break;
    default:
        return ENOSYS;
    }
    memset(&msg->o, 0, sizeof msg->o);
    msg->o.nbytes = nbytes;
    return _RESMGR_PTR(ctp, &msg->o, sizeof msg->o + nbytes);
}

static int io_write(resmgr_context_t *ctp, io_write_t *msg, RESMGR_OCB_T *ocb)
{
    int status = iofunc_write_verify(ctp, msg, ocb, NULL);
    if (status != EOK)
        return status;
    channel_t *ch = channel_of(ocb);
    size_t n = _IO_WRITE_GET_NBYTES(msg);
    char buf[128];
    if (n >= sizeof buf)
        return E2BIG;
    if (resmgr_msgget(ctp, buf, n, sizeof msg->i) != (int)n)
        return EIO;
    buf[n] = '\0';
    irled_request_t req;
    irled_pulse_t out;
    if (sscanf(buf, "pulse %u %u %u %u", &req.current_ma, &req.exposure_us, &req.readout_us, &req.frame_period_us) == 4) {
        ch->enabled = 1;
        int r = arm(ch, &req, &out);
        if (r != EOK)
            return r;
    } else if (strncmp(buf, "off", 3) == 0) {
        ch->enabled = 0;
        if (ch->shm)
            memset(ch->shm, 0, sizeof *ch->shm);
    } else {
        return EINVAL;
    }
    _IO_SET_WRITE_NBYTES(ctp, n);
    return EOK;
}

static int io_read(resmgr_context_t *ctp, io_read_t *msg, RESMGR_OCB_T *ocb)
{
    int status = iofunc_read_verify(ctp, msg, ocb, NULL);
    if (status != EOK)
        return status;
    channel_t *ch = channel_of(ocb);
    char line[192];
    int len = snprintf(line, sizeof line, "%s armed %llu refused %llu last %umA %uus duty %uppm status %s\n", ch->name,
                       (unsigned long long)ch->counters.armed, (unsigned long long)ch->counters.refused, ch->counters.last.current_ma,
                       ch->counters.last.width_us, ch->counters.last.duty_ppm, irled_status_text((irled_status_t)ch->counters.last_status));
    size_t off = ocb->offset;
    if (off >= (size_t)len) {
        _IO_SET_READ_NBYTES(ctp, 0);
        return _RESMGR_NPARTS(0);
    }
    size_t want = _IO_READ_GET_NBYTES(msg);
    size_t give = (size_t)len - off < want ? (size_t)len - off : want;
    ocb->offset += give;
    _IO_SET_READ_NBYTES(ctp, give);
    return _RESMGR_PTR(ctp, line + off, give);
}

static int open_shm(channel_t *ch)
{
    char name[64];
    snprintf(name, sizeof name, "/vigil-irled-%s", ch->name);
    int fd = shm_open(name, O_RDWR | O_CREAT, 0644);
    if (fd < 0 || ftruncate(fd, sizeof(irled_pulse_t)) != 0) {
        perror("irled: shm");
        return -1;
    }
    ch->shm = mmap(NULL, sizeof(irled_pulse_t), PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (ch->shm == MAP_FAILED) {
        perror("irled: mmap");
        ch->shm = NULL;
        return -1;
    }
    return 0;
}

int main(int argc, char **argv)
{
    int sim = 0, chosen = 0;
    int want[NCHANNELS] = {0};
    for (int i = 1; i < argc; i++) {
        if (strcmp(argv[i], "-s") == 0) {
            sim = 1;
        } else if (strcmp(argv[i], "-c") == 0 && i + 1 < argc) {
            const char *n = argv[++i];
            for (size_t c = 0; c < NCHANNELS; c++)
                if (strcmp(channels[c].name, n) == 0) {
                    want[c] = 1;
                    chosen = 1;
                }
        } else {
            fprintf(stderr, "usage: irled [-s] [-c ceiling|head]...\n");
            return 2;
        }
    }
    dispatch_t *dpp = dispatch_create();
    if (!dpp) {
        perror("irled: dispatch_create");
        return 1;
    }
    static resmgr_connect_funcs_t connect_funcs;
    static resmgr_io_funcs_t io_funcs;
    iofunc_func_init(_RESMGR_CONNECT_NFUNCS, &connect_funcs, _RESMGR_IO_NFUNCS, &io_funcs);
    io_funcs.devctl = io_devctl;
    io_funcs.write = io_write;
    io_funcs.read = io_read;
    resmgr_attr_t rattr;
    memset(&rattr, 0, sizeof rattr);
    rattr.nparts_max = 1;
    rattr.msg_max_size = 2048;
    for (size_t c = 0; c < NCHANNELS; c++) {
        if (chosen && !want[c])
            continue;
        channel_t *ch = &channels[c];
        if (sim && open_shm(ch) != 0)
            return 1;
        char path[64];
        snprintf(path, sizeof path, "/dev/irled/%s", ch->name);
        iofunc_attr_init(&ch->attr, S_IFCHR | 0660, NULL, NULL);
        if (resmgr_attach(dpp, &rattr, path, _FTYPE_ANY, 0, &connect_funcs, &io_funcs, &ch->attr) == -1) {
            perror("irled: resmgr_attach");
            return 1;
        }
        ch->attached = 1;
    }
    dispatch_context_t *ctp = dispatch_context_alloc(dpp);
    for (;;) {
        if ((ctp = dispatch_block(ctp)) == NULL) {
            perror("irled: dispatch_block");
            return 1;
        }
        dispatch_handler(ctp);
    }
}
