import { describe, expect, it } from 'vitest';
import { daysLabel, lookLabel, newDraft, offsetLabel, upcoming, whenLabel } from '../schedules.ts';
import type { Schedule } from '../../types.ts';

const BA = 'America/Argentina/Buenos_Aires';
// viernes 9/10/2026 14:48 en Buenos Aires
const now = Date.UTC(2026, 9, 9, 17, 48);

describe('horarios', () => {
  it('nombra los días como se dicen', () => {
    expect(daysLabel([0, 1, 2, 3, 4, 5, 6])).toBe('Todos los días');
    expect(daysLabel([5, 4, 3, 2, 1])).toBe('Lun a vie');
    expect(daysLabel([6, 0])).toBe('Fin de semana');
    expect(daysLabel([])).toBe('Una sola vez');
    expect(daysLabel([0, 1, 3])).toBe('Lun, Mié, Dom');
  });

  it('dice cuándo es en criollo', () => {
    expect(whenLabel(Date.UTC(2026, 9, 9, 22, 5), now, BA)).toBe('hoy 19:05');
    expect(whenLabel(Date.UTC(2026, 9, 10, 2, 30), now, BA)).toBe('hoy 23:30');
    expect(whenLabel(Date.UTC(2026, 9, 10, 10, 30), now, BA)).toBe('mañana 07:30');
    expect(whenLabel(Date.UTC(2026, 9, 12, 10, 30), now, BA)).toBe('el lunes 07:30');
    expect(whenLabel(Date.UTC(2026, 9, 24, 10, 30), now, BA)).toBe('el 24/10 07:30');
  });

  it('describe el desfasaje y el look', () => {
    expect(offsetLabel(0)).toBe('justo');
    expect(offsetLabel(-15)).toBe('15 min antes');
    expect(offsetLabel(90)).toBe('1 h 30 min después');
    expect(offsetLabel(-60)).toBe('1 h antes');
    expect(lookLabel({ look: 'white', brightness: 35, temperature: 12 })).toBe('en relax');
    expect(lookLabel({ look: 'white', brightness: 50, temperature: 50 })).toBe('al 50% · 4600 K');
    expect(lookLabel({ look: 'keep', brightness: 50, temperature: 50 })).toBe('como estaba');
  });

  it('arranca uno nuevo a la próxima hora en punto', () => {
    expect(newDraft(now, BA).time).toBe('15:00');
    expect(newDraft(Date.UTC(2026, 9, 10, 2, 30), BA).time).toBe('00:00');
  });

  it('el próximo es el activo que corre antes', () => {
    const s = (id: string, enabled: boolean, next: number | null) => ({ id, enabled, next }) as Schedule;
    expect(upcoming([s('a', true, 300), s('b', false, 100), s('c', true, 200), s('d', true, null)])?.id).toBe('c');
    expect(upcoming([s('b', false, 100)])).toBeUndefined();
  });
});
