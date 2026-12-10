/* Strobe policy: see irled_policy.h. Pure C, no OS calls; tested on the host (test_policy.c). */
#include "irled_policy.h"

static uint32_t vf_max_mv(uint32_t ma)
{
    /* Datasheet maxima at 1.5 A and 3 A; linear between them, the 1.5 A value below [D]. */
    if (ma <= 1500u)
        return IRLED_VF_MAX_MV_1500;
    return IRLED_VF_MAX_MV_1500 + (uint32_t)(((uint64_t)(ma - 1500u) * (IRLED_VF_MAX_MV_3000 - IRLED_VF_MAX_MV_1500)) / 1500u);
}

irled_status_t irled_plan(const irled_request_t *req, irled_pulse_t *out)
{
    if (req->current_ma == 0 || req->frame_period_us == 0 || req->exposure_us == 0)
        return IRLED_ERR_ZERO;
    uint64_t width = (uint64_t)req->exposure_us + req->readout_us;
    if (width > req->frame_period_us)
        return IRLED_ERR_DUTY;
    uint32_t duty_ppm = (uint32_t)((width * 1000000u) / req->frame_period_us);
    if (req->current_ma > IRLED_MAX_PULSE_MA)
        return IRLED_ERR_PULSE_LIMIT;
    if (req->current_ma > IRLED_MAX_CONT_MA &&
        (width > IRLED_HIGH_PULSE_MAX_US || duty_ppm > IRLED_HIGH_PULSE_MAX_DUTY_PPM))
        return IRLED_ERR_CURRENT;
    uint64_t avg_mw = ((uint64_t)req->current_ma * vf_max_mv(req->current_ma) / 1000u) * duty_ppm / 1000000u;
    if (avg_mw > IRLED_PTOT_MAX_MW)
        return IRLED_ERR_POWER;
    out->start_offset_us = 0;
    out->width_us = (uint32_t)width;
    out->current_ma = req->current_ma;
    out->duty_ppm = duty_ppm;
    out->avg_power_mw = (uint32_t)avg_mw;
    return IRLED_OK;
}

const char *irled_status_text(irled_status_t s)
{
    switch (s) {
    case IRLED_OK: return "ok";
    case IRLED_ERR_ZERO: return "zero current, exposure or period";
    case IRLED_ERR_CURRENT: return "above 1500 mA needs tp <= 800 us and D <= 0.005";
    case IRLED_ERR_PULSE_LIMIT: return "above the 3000 mA pulsed maximum";
    case IRLED_ERR_POWER: return "average power above Ptot 5.8 W";
    case IRLED_ERR_DUTY: return "pulse longer than the frame period";
    }
    return "unknown";
}
