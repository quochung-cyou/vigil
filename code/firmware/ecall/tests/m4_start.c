/*
 * Reset for the Cortex-M4 test image on QEMU mps2-an386: the vector table
 * (initial stack, reset), then newlib's semihosting C runtime (rdimon crt0
 * `_start`: zero .bss, fetch argv over semihosting, call main, exit).
 */
#include <stdint.h>

extern uint32_t __stack;
extern void _start(void);

void Reset_Handler(void);
void Fault_Handler(void);

void Reset_Handler(void)
{
    _start();
    for (;;) {
    }
}

void Fault_Handler(void)
{
    for (;;) {
    }
}

__attribute__((section(".vectors"), used)) static const void *const vectors[] = {
    &__stack,
    (const void *)Reset_Handler,
    (const void *)Fault_Handler, /* NMI */
    (const void *)Fault_Handler, /* HardFault */
    (const void *)Fault_Handler, /* MemManage */
    (const void *)Fault_Handler, /* BusFault */
    (const void *)Fault_Handler, /* UsageFault */
};
