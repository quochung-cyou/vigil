/*
 * IR illuminator strobe policy for the ceiling node: 4 x ams OSRAM SFH 4715AS
 * (850 nm), pulsed in step with the camera's exposure.
 *
 * Limits [DS] (SFH 4715AS datasheet, "Maximum Ratings", TA = 25 C):
 *   forward current IF          <= 1500 mA (any pulse length)
 *   pulsed forward current      <= 3000 mA only for tp <= 800 us and duty D <= 0.005
 *   power consumption Ptot      <= 5.8 W  (checked as IF * VF over a frame period, VF at the pulse current)
 * VF [DS]: max 3.85 V at 1.5 A / 100 us, max 4.5 V at 3 A / 100 us (datasheet "Forward voltage").
 *
 * Timing [D]: the IMX708 is a rolling-shutter sensor. For every row to see the
 * same illumination the pulse spans from the start of the first row's
 * exposure to the end of the last row's: pulse = exposure + readout skew,
 * starting at the frame's first-row exposure start. The camera service reports
 * each frame's timing; the driver arms the pulse.
 */
#ifndef VIGIL_IRLED_POLICY_H
#define VIGIL_IRLED_POLICY_H

#include <stdint.h>

#define IRLED_MAX_CONT_MA 1500u
#define IRLED_MAX_PULSE_MA 3000u
#define IRLED_HIGH_PULSE_MAX_US 800u
#define IRLED_HIGH_PULSE_MAX_DUTY_PPM 5000u /* D <= 0.005 */
#define IRLED_PTOT_MAX_MW 5800u
#define IRLED_VF_MAX_MV_1500 3850u
#define IRLED_VF_MAX_MV_3000 4500u

typedef struct {
    uint32_t current_ma;     /* per LED */
    uint32_t exposure_us;    /* sensor exposure per row */
    uint32_t readout_us;     /* first-row to last-row start skew */
    uint32_t frame_period_us;
} irled_request_t;

typedef struct {
    uint32_t start_offset_us; /* from the frame's first-row exposure start */
    uint32_t width_us;
    uint32_t current_ma;
    uint32_t duty_ppm;
    uint32_t avg_power_mw;    /* per LED, averaged over the frame period */
} irled_pulse_t;

typedef enum {
    IRLED_OK = 0,
    IRLED_ERR_ZERO = 1,         /* zero current, width or period */
    IRLED_ERR_CURRENT = 2,      /* above 1500 mA and not a short, low-duty pulse */
    IRLED_ERR_PULSE_LIMIT = 3,  /* above 3000 mA */
    IRLED_ERR_POWER = 4,        /* average power above Ptot */
    IRLED_ERR_DUTY = 5,         /* pulse longer than the frame period */
} irled_status_t;

irled_status_t irled_plan(const irled_request_t *req, irled_pulse_t *out);
const char *irled_status_text(irled_status_t s);

#endif
