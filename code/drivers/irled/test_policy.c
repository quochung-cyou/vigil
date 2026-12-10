/* Host test of the strobe policy: cc -o test_policy test_policy.c irled_policy.c && ./test_policy */
#include <stdio.h>
#include "irled_policy.h"

static int fails = 0;
#define EXPECT(cond, msg) do { if (!(cond)) { printf("FAIL: %s\n", msg); fails++; } } while (0)

int main(void)
{
    irled_pulse_t p;
    /* PLAN section 16 design: 1 A, 10 ms exposure, 10 fps. Rolling-shutter skew 0 here: the pulse is the exposure. */
    irled_request_t plan = { 1000, 10000, 0, 100000 };
    EXPECT(irled_plan(&plan, &p) == IRLED_OK, "1 A / 10 ms / 10 fps is within the ratings");
    EXPECT(p.width_us == 10000 && p.duty_ppm == 100000, "10 % duty");
    /* The rolling-shutter skew lengthens the pulse. */
    irled_request_t skew = { 1000, 10000, 15000, 100000 };
    EXPECT(irled_plan(&skew, &p) == IRLED_OK && p.width_us == 25000, "pulse covers exposure + readout");
    /* 2 A for 10 ms is above IF max: refused. */
    irled_request_t hot = { 2000, 10000, 0, 100000 };
    EXPECT(irled_plan(&hot, &p) == IRLED_ERR_CURRENT, "2 A needs a short, low-duty pulse");
    /* 3 A for 400 us at 5 fps (D = 0.002) is allowed by the pulsed rating. */
    irled_request_t flash = { 3000, 400, 0, 200000 };
    EXPECT(irled_plan(&flash, &p) == IRLED_OK, "3 A / 400 us / D 0.002 allowed");
    irled_request_t over = { 3100, 400, 0, 200000 };
    EXPECT(irled_plan(&over, &p) == IRLED_ERR_PULSE_LIMIT, "above 3 A refused");
    /* Continuous 1.5 A: 1.5 A x 3.85 V = 5.78 W just under Ptot. */
    irled_request_t cont = { 1500, 100000, 0, 100000 };
    EXPECT(irled_plan(&cont, &p) == IRLED_OK && p.avg_power_mw <= IRLED_PTOT_MAX_MW, "1.5 A continuous at the Ptot limit");
    irled_request_t longp = { 1000, 90000, 20000, 100000 };
    EXPECT(irled_plan(&longp, &p) == IRLED_ERR_DUTY, "pulse longer than the frame refused");
    printf("%s\n", fails ? "policy: FAIL" : "policy: OK");
    return fails != 0;
}
