/*
 * camd's use of QNX Video Capture (QNX SDP 8.0, vcapture/capture.h), in the
 * order the Video Capture Developer's Guide gives ("Implementing video
 * capture"): create a context, select the device and source, set the
 * destination format and size, let the driver allocate the frame buffers
 * (capture_create_buffers, so no Screen buffers are needed), enable, update,
 * then capture_get_frame / capture_release_frame per frame.
 *
 * Frames are taken in YUY2 (SCREEN_FORMAT_YUY2: Y0 U Y1 V, 2 bytes per pixel),
 * and only the luminance is returned: the room node's camera is an IR camera,
 * so Y is the IR intensity the perception model is trained on.
 */
#include <errno.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <screen/screen.h>
#include <vcapture/capture.h>

typedef struct {
    capture_context_t ctx;
    void **buffers;
    int32_t width, height, stride, nbuffers;
} vc_cam;

/* Returns 0 and the camera in *out, or a negative step number (which call
 * failed) with errno set. */
int vc_open(int32_t device, int32_t source, int32_t width, int32_t height, int32_t nbuffers, void **out) {
    vc_cam *c = calloc(1, sizeof *c);
    if (!c) return -1;
    c->width = width;
    c->height = height;
    c->stride = width * 2;
    c->nbuffers = nbuffers;
    c->ctx = capture_create_context(0);
    if (!c->ctx) { free(c); return -2; }
    if (capture_set_property_i(c->ctx, CAPTURE_PROPERTY_DEVICE, device) != 0) goto fail3;
    if (capture_is_property(c->ctx, CAPTURE_PROPERTY_SRC_INDEX) &&
        capture_set_property_i(c->ctx, CAPTURE_PROPERTY_SRC_INDEX, source) != 0) goto fail4;
    if (capture_set_property_i(c->ctx, CAPTURE_PROPERTY_DST_FORMAT, SCREEN_FORMAT_YUY2) != 0) goto fail5;
    if (capture_set_property_i(c->ctx, CAPTURE_PROPERTY_DST_WIDTH, width) != 0) goto fail5;
    if (capture_set_property_i(c->ctx, CAPTURE_PROPERTY_DST_HEIGHT, height) != 0) goto fail5;
    if (capture_set_property_i(c->ctx, CAPTURE_PROPERTY_DST_STRIDE, c->stride) != 0) goto fail5;
    if (capture_set_property_i(c->ctx, CAPTURE_PROPERTY_DST_NBYTES, c->stride * height) != 0) goto fail5;
    if (capture_set_property_i(c->ctx, CAPTURE_PROPERTY_FRAME_NBUFFERS, nbuffers) != 0) goto fail6;
    if (capture_create_buffers(c->ctx, CAPTURE_PROPERTY_FRAME_BUFFERS) != 0) goto fail6;
    if (capture_get_property_p(c->ctx, CAPTURE_PROPERTY_FRAME_BUFFERS, (void **)&c->buffers) != 0 || !c->buffers) goto fail6;
    if (capture_set_property_i(c->ctx, CAPTURE_ENABLE, 1) != 0) goto fail7;
    if (capture_update(c->ctx, 0) != 0) goto fail7;
    *out = c;
    return 0;
fail3: { int e = errno; capture_destroy_context(c->ctx); free(c); errno = e; return -3; }
fail4: { int e = errno; capture_destroy_context(c->ctx); free(c); errno = e; return -4; }
fail5: { int e = errno; capture_destroy_context(c->ctx); free(c); errno = e; return -5; }
fail6: { int e = errno; capture_destroy_context(c->ctx); free(c); errno = e; return -6; }
fail7: { int e = errno; capture_destroy_context(c->ctx); free(c); errno = e; return -7; }
}

/* The driver's description of the selected device (CAPTURE_PROPERTY_DEVICE_INFO), or "". */
const char *vc_device_info(void *h) {
    vc_cam *c = h;
    const char *info = NULL;
    if (capture_is_property(c->ctx, CAPTURE_PROPERTY_DEVICE_INFO) &&
        capture_get_property_p(c->ctx, CAPTURE_PROPERTY_DEVICE_INFO, (void **)&info) == 0 && info)
        return info;
    return "";
}

/* Wait up to timeout_ns for the next frame; copy its luminance (width × height
 * bytes) into luma. Returns 0, or -1 with errno set (ETIMEDOUT on timeout). */
int vc_next(void *h, uint64_t timeout_ns, uint8_t *luma) {
    vc_cam *c = h;
    int idx = capture_get_frame(c->ctx, timeout_ns, 0);
    if (idx < 0 || idx >= c->nbuffers) return -1;
    const uint8_t *frame = c->buffers[idx];
    for (int32_t y = 0; y < c->height; y++) {
        const uint8_t *row = frame + (size_t)y * (size_t)c->stride;
        uint8_t *out = luma + (size_t)y * (size_t)c->width;
        for (int32_t x = 0; x < c->width; x++) out[x] = row[2 * x];
    }
    if (capture_release_frame(c->ctx, (uint32_t)idx) != 0) return -1;
    return 0;
}

void vc_close(void *h) {
    vc_cam *c = h;
    capture_set_property_i(c->ctx, CAPTURE_ENABLE, 0);
    capture_update(c->ctx, 0);
    capture_destroy_context(c->ctx);
    free(c);
}
