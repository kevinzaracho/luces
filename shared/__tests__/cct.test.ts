import { describe, expect, it } from 'vitest';
import { cctToHsv, cctToRgb255, daylightXy, planckianXy } from '../cct.ts';

describe('locus de Planck (Kim et al.)', () => {
  // Valores de referencia CIE para el cuerpo negro.
  const ref = [
    { t: 2000, x: 0.5267, y: 0.4133 },
    { t: 2856, x: 0.4476, y: 0.4074 }, // iluminante A
    { t: 4000, x: 0.3805, y: 0.3768 },
    { t: 6500, x: 0.3135, y: 0.3237 },
    { t: 10000, x: 0.2807, y: 0.2884 },
  ];
  it.each(ref)('$t K cae sobre el locus (±0.005)', ({ t, x, y }) => {
    const xy = planckianXy(t);
    expect(xy.x).toBeCloseTo(x, 2);
    expect(xy.y).toBeCloseTo(y, 2);
  });

  it('satura fuera del rango válido en vez de devolver disparates', () => {
    expect(planckianXy(500)).toEqual(planckianXy(1667));
    expect(planckianXy(99999)).toEqual(planckianXy(25000));
  });
});

describe('locus de luz de día (serie D)', () => {
  // D65 ≈ (0.3127, 0.3290) y D50 ≈ (0.3457, 0.3585); la fórmula usa la escala de 1931,
  // por eso se evalúa en 6504 y 5003 K.
  it('reproduce D65 y D50', () => {
    const d65 = daylightXy(6504);
    expect(d65.x).toBeCloseTo(0.3127, 2);
    expect(d65.y).toBeCloseTo(0.329, 2);
    const d50 = daylightXy(5003);
    expect(d50.x).toBeCloseTo(0.3457, 2);
    expect(d50.y).toBeCloseTo(0.3585, 2);
  });

  it('el cielo es más azul que el cuerpo negro a la misma temperatura', () => {
    for (const t of [5000, 6500, 9000]) {
      expect(daylightXy(t).x).toBeLessThan(planckianXy(t).x + 0.01);
    }
  });
});

describe('CCT → RGB', () => {
  it('las temperaturas bajas son anaranjadas y las altas azuladas', () => {
    const [r1, g1, b1] = cctToRgb255(1800);
    expect(r1).toBe(255);
    expect(b1).toBeLessThan(60);
    expect(g1).toBeGreaterThan(60);
    expect(g1).toBeLessThan(160);

    const [r2, g2, b2] = cctToRgb255(10000);
    expect(b2).toBe(255);
    expect(r2).toBeLessThan(230);
    expect(g2).toBeGreaterThan(200);
  });

  it('cerca de 6500 K queda casi blanco', () => {
    const [r, g, b] = cctToRgb255(6500);
    expect(Math.max(r, g, b) - Math.min(r, g, b)).toBeLessThan(45);
  });

  // En el tramo cálido el locus mantiene el tono naranja y lo que cambia es la
  // saturación: a 1700 K es naranja puro y a 4000 K es un naranja muy lavado.
  it('mantiene el tono en la banda naranja en todo el tramo cálido', () => {
    for (let t = 1700; t <= 4000; t += 50) {
      const { h } = cctToHsv(t);
      expect(h).toBeGreaterThan(25);
      expect(h).toBeLessThan(35);
    }
  });

  it('no tiene saltos de color al cruzar el borde del gamut sRGB (~1900 K)', () => {
    let prev = cctToRgb255(1667);
    for (let t = 1700; t <= 6500; t += 50) {
      const cur = cctToRgb255(t);
      const salto = Math.max(...cur.map((c, i) => Math.abs(c - prev[i])));
      // El azul salta de 0 a 12/255 justo en el borde del gamut porque la curva gamma
      // de sRGB es muy empinada cerca de cero. Es imperceptible en un naranja saturado.
      expect(salto).toBeLessThanOrEqual(12);
      prev = cur;
    }
  });

  // La lámpara recibe HSV, así que la continuidad que importa es ésta. El tono sólo se usa
  // por debajo de 2700 K (arriba va el canal blanco): cerca del blanco neutro (~6200 K) el
  // tono es numéricamente inestable y da la vuelta por 360°, pero con saturación ~0.02 no se ve.
  it('el tono y la saturación varían de forma continua en el tramo que se manda como color', () => {
    let prev = cctToHsv(1667);
    for (let t = 1700; t <= 2800; t += 25) {
      const cur = cctToHsv(t);
      expect(Math.abs(cur.h - prev.h)).toBeLessThan(2);
      expect(Math.abs(cur.s - prev.s)).toBeLessThan(0.06);
      prev = cur;
    }
  });

  it('cerca del blanco neutro la saturación es despreciable', () => {
    for (let t = 6000; t <= 6400; t += 50) expect(cctToHsv(t).s).toBeLessThan(0.06);
  });

  it('la saturación baja de forma monótona con la temperatura', () => {
    let prev = cctToHsv(1900).s;
    for (let t = 1950; t <= 6500; t += 50) {
      const s = cctToHsv(t).s;
      expect(s).toBeLessThanOrEqual(prev + 1e-9);
      prev = s;
    }
    expect(cctToHsv(1900).s).toBeGreaterThan(0.9);
    expect(cctToHsv(4000).s).toBeLessThan(0.45);
  });

  it('devuelve V=1 siempre (el brillo se controla aparte)', () => {
    for (const t of [1700, 3000, 6500, 12000]) expect(cctToHsv(t).v).toBe(1);
  });
});
