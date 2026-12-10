/*
 * Thin C shim over QNX OS 8.0 native message passing, called from Rust.
 *
 * API used (QNX 8.0 C Library Reference, qnx.com):
 *   name_attach_t* name_attach(dispatch_t*, const char* path, unsigned flags)   <sys/dispatch.h>
 *   int            name_detach(name_attach_t*, unsigned flags)
 *   int            name_open(const char* name, int flags)
 *   int            name_close(int coid)
 *   rcvid_t        MsgReceive(int chid, void* msg, size_t bytes, struct _msg_info* info)  <sys/neutrino.h>
 *   long           MsgSend(int coid, const void* smsg, size_t sbytes, void* rmsg, size_t rbytes)
 *   MsgReply / MsgError / ConnectDetach
 * In QNX 8.0 receive IDs are rcvid_t (64-bit) (QNX 8.0 migration guide, kernel).
 *
 * Message rules:
 *   - Application messages start with a 16-bit type above _IO_MAX (the QNX
 *     docs reserve 0.._IO_MAX = 0..511 for system messages). Vigil uses 0x1000.
 *   - The connect message that name_open() sends is answered with EOK; other
 *     system-range messages get ENOSYS; disconnect pulses detach the client.
 *     [verify on target: the 8.0 pages fetched do not show _IO_CONNECT
 *     handling; this is the classic name_attach server pattern.]
 *   - The reply status carries the number of reply bytes, because MsgSend()
 *     returns the status given to MsgReply().
 */
#include <errno.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <sys/dispatch.h>
#include <sys/iofunc.h>
#include <sys/iomsg.h>
#include <sys/neutrino.h>

void *vq_attach(const char *name)
{
    return name_attach(NULL, name, 0);
}

int vq_detach(void *att)
{
    return name_detach((name_attach_t *)att, 0);
}

/* Receive the next application message into buf. Handles connect messages and
 * pulses internally. Returns the rcvid (> 0) and sets *len to the bytes
 * received (*total to the bytes the client sent), or -1 with errno set. */
int64_t vq_receive(void *att, void *buf, size_t cap, size_t *len, size_t *total)
{
    name_attach_t *a = (name_attach_t *)att;
    for (;;) {
        struct _msg_info info;
        rcvid_t rcvid = MsgReceive(a->chid, buf, cap, &info);
        if (rcvid == -1) {
            return -1;
        }
        if (rcvid == 0) {
            struct _pulse *p = (struct _pulse *)buf;
            if (p->code == _PULSE_CODE_DISCONNECT) {
                ConnectDetach(p->scoid);
            }
            continue;
        }
        uint16_t type;
        memcpy(&type, buf, sizeof type);
        if (type == _IO_CONNECT) {
            MsgReply(rcvid, EOK, NULL, 0);
            continue;
        }
        if (type <= _IO_MAX) {
            MsgError(rcvid, ENOSYS);
            continue;
        }
        if (info.srcmsglen < 0 || (size_t)info.srcmsglen > cap) {
            /* The sender's message does not fit: fail that send, keep serving. */
            MsgError(rcvid, EMSGSIZE);
            continue;
        }
        *len = info.msglen;
        *total = info.srcmsglen;
        return (int64_t)rcvid;
    }
}

int vq_reply(int64_t rcvid, const void *buf, size_t len)
{
    return MsgReply((rcvid_t)rcvid, (long)len, buf, len);
}

int vq_error(int64_t rcvid, int err)
{
    return MsgError((rcvid_t)rcvid, err);
}

/* Unblock a sender whose message is not ours (bad header): it gets EBADMSG. */
int vq_reject(int64_t rcvid)
{
    return MsgError((rcvid_t)rcvid, EBADMSG);
}

int vq_open(const char *name)
{
    return name_open(name, 0);
}

int vq_close(int coid)
{
    return name_close(coid);
}

/* Returns the reply length (the server's reply status) or -1 with errno set. */
long vq_send(int coid, const void *smsg, size_t slen, void *rmsg, size_t rcap)
{
    return MsgSend(coid, smsg, slen, rmsg, rcap);
}
