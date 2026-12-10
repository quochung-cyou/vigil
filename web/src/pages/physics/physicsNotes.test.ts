import { describe, expect, it } from 'vitest';
import { parseNote } from './physicsNotes';

describe('parseNote', () => {
  it('splits the label from the detail at the first colon', () => {
    expect(parseNote('Radar: A121 60 GHz model: per sweep')).toEqual({
      label: 'Radar',
      detail: 'A121 60 GHz model: per sweep',
      icon: 'sensor',
    });
  });

  it('chooses an icon by subject', () => {
    expect(parseNote('Robot: unicycle').icon).toBe('robot');
    expect(parseNote('Alarms: rules').icon).toBe('bell');
    expect(parseNote('Resident and staff: scripted').icon).toBe('resident');
    expect(parseNote('Perception: true states').icon).toBe('eye');
    expect(parseNote('Not in this recording: optics').icon).toBe('info');
  });

  it('keeps a note without a colon as a label', () => {
    expect(parseNote('Plain note')).toEqual({ label: 'Plain note', detail: '', icon: 'info' });
  });
});
