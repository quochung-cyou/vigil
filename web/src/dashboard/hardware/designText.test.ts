import { describe, expect, it } from 'vitest';
import assemblyText from '../../../public/hardware/assembly.json?raw';
import robotText from '../../../public/hardware/robot.json?raw';
import { shownDesignText } from './designText';

/** Every string in a JSON value. */
const strings = (v: unknown): string[] =>
  typeof v === 'string' ? [v] : Array.isArray(v) ? v.flatMap(strings) : v && typeof v === 'object' ? Object.values(v).flatMap(strings) : [];

describe('shownDesignText', () => {
  it('drops the design-review notes and keeps the design facts', () => {
    expect(shownDesignText('GPIO strobe to the LED driver (open)')).toBe('GPIO strobe to the LED driver');
    expect(
      shownDesignText('with torque off its gravity holding brake holds the head (open: Neck lift mechanism)'),
    ).toBe('with torque off its gravity holding brake holds the head');
    expect(
      shownDesignText(
        "acconeer-a121: half-power beam width; display range 1 m [D]; position on the head's front face [D] until layout places the head boards",
      ),
    ).toBe("acconeer-a121: half-power beam width; display range 1 m [D]; position on the head's front face [D]");
    expect(shownDesignText("beside the CC1312R's X48M pins until the pendant board is laid out [D]")).toBe(
      "beside the CC1312R's X48M pins [D]",
    );
    // Only a pending note: no fact left, so no line at all.
    expect(shownDesignText('allocation: pendant enclosure pending')).toBe('');
    expect(
      shownDesignText('2× Preci-Dip 90738-AS spring-loaded contacts (vigil-hw `charge`). Source: Digi-Key 1212-90738-AS-ND, not stocked, 30-week lead (read 2026-11-14)'),
    ).toBe('2× Preci-Dip 90738-AS spring-loaded contacts (vigil-hw `charge`).');
    expect(shownDesignText('Raspberry Pi 5, 8 GB')).toBe('Raspberry Pi 5, 8 GB');
  });

  it('leaves no such note in the shipped buses, sources, notes and part names', () => {
    const asm = JSON.parse(assemblyText) as { devices: unknown[] };
    const robot = JSON.parse(robotText) as { bom: { prototype: string }[]; wiring: unknown };
    const texts = [...strings(asm.devices), ...robot.bom.map((b) => b.prototype), ...strings(robot.wiring)];
    for (const text of texts) {
      const s = shownDesignText(text);
      expect(s).not.toMatch(/\(open\b|\buntil (?:layout|the \w+ board|their drawings)|\bpending\b|not stocked/);
      // What stripping changed never leaves a bare label ("allocation"): a fact, or nothing.
      if (s !== text && s !== '') expect(s, text).toMatch(/\s/);
    }
  });
});
