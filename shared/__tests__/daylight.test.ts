import { describe, expect, it } from 'vitest';
import {
  DEFAULT_DAYLIGHT, brightnessFromIlluminance, clearSkyCct, clearSkyIlluminance, cloudAttenuation,
  BRIGHTNESS_PROFILES, cloudFromRadiation, directBeamCct, evaluate, globalCct, lightTarget,
  overcastCct, radiationConfidence, skyLight, skyPhase, sunDiscFraction, type SkyLight,
} from '../daylight.ts';

/** Referencia: modelo ATMOS (USNO Circular 171) y CCT de Peyvandi et al. 2016. */
const REF: { h: number; lux: number; cctGlobal: number }[] = [
  { h: 90, lux: 123789, cctGlobal: 5980 }, { h: 60, lux: 102945, cctGlobal: 5854 },
  { h: 45, lux: 80015, cctGlobal: 5727 }, { h: 30, lux: 51263, cctGlobal: 5507 },
  { h: 20, lux: 30505, cctGlobal: 5269 }, { h: 15, lux: 20348, cctGlobal: 5130 },
  { h: 10, lux: 11080, cctGlobal: 5078 }, { h: 5, lux: 4085, cctGlobal: 6100 },
  { h: 3, lux: 2398, cctGlobal: 8191 }, { h: 2, lux: 1780, cctGlobal: 9797 },
  { h: 0, lux: 757, cctGlobal: 11900 }, { h: -2, lux: 169, cctGlobal: 12800 },
  { h: -4, lux: 24.4, cctGlobal: 13600 }, { h: -6, lux: 2.99, cctGlobal: 14500 },
];

describe('iluminancia con cielo despejado (ATMOS)', () => {
  it.each(REF)('h=$h° da $lux lux (±1%)', ({ h, lux }) => {
    expect(clearSkyIlluminance(h).total).toBeCloseTo(lux, -Math.log10(lux * 0.01));
  });

  it('el crepúsculo civil termina en ~3 lux y el astronómico es prácticamente oscuridad', () => {
    expect(clearSkyIlluminance(-6).total).toBeGreaterThan(2.5);
    expect(clearSkyIlluminance(-6).total).toBeLessThan(4);
    expect(clearSkyIlluminance(-18).total).toBeLessThan(0.01);
  });

  it('decrece de forma monótona al bajar el sol', () => {
    let prev = Infinity;
    for (let h = 90; h >= -18; h -= 1) {
      const lux = clearSkyIlluminance(h).total;
      expect(lux).toBeLessThan(prev);
      prev = lux;
    }
  });

  it('separa haz directo y difusa: de noche todo es difusa, al mediodía manda el haz', () => {
    expect(clearSkyIlluminance(-6).direct).toBe(0);
    const alto = clearSkyIlluminance(60);
    expect(alto.direct / alto.total).toBeGreaterThan(0.85);
  });
});

describe('temperatura de color del cielo despejado', () => {
  it.each(REF)('h=$h° da un CCT global de $cctGlobal K (±2%)', ({ h, cctGlobal }) => {
    expect(Math.abs(globalCct(h) - cctGlobal) / cctGlobal).toBeLessThan(0.02);
  });

  it('el haz directo se enrojece cerca del horizonte', () => {
    expect(directBeamCct(2)).toBeGreaterThan(1900);
    expect(directBeamCct(2)).toBeLessThan(2300);
    expect(directBeamCct(60)).toBeGreaterThan(5300);
    let prev = 0;
    for (let h = 0; h <= 90; h += 1) {
      const t = directBeamCct(h);
      expect(t).toBeGreaterThanOrEqual(prev - 1e-9);
      prev = t;
    }
  });

  it('la luz global se vuelve MÁS AZUL al atardecer, al revés que el haz', () => {
    expect(globalCct(0)).toBeGreaterThan(globalCct(30));
    expect(directBeamCct(2)).toBeLessThan(directBeamCct(30));
  });

  it('el mínimo de la luz global cae cerca de los 10° de altura', () => {
    let min = { h: 0, t: Infinity };
    for (let h = 0; h <= 90; h += 0.5) {
      const t = globalCct(h);
      if (t < min.t) min = { h, t };
    }
    expect(min.h).toBeGreaterThan(6);
    expect(min.h).toBeLessThan(14);
  });

  it('el peso del sol directo decide si el atardecer es dorado o azul', () => {
    const ventanaAlSol = clearSkyCct(2, 1);
    const equilibrado = clearSkyCct(2, 0.5);
    const sinSolDirecto = clearSkyCct(2, 0);
    expect(ventanaAlSol).toBeLessThan(3000);
    expect(sinSolDirecto).toBeGreaterThan(9000);
    expect(equilibrado).toBeGreaterThan(ventanaAlSol);
    expect(equilibrado).toBeLessThan(sinSolDirecto);
    expect(equilibrado).toBeLessThan(4800); // se lee como hora dorada, no como cielo azul
  });
});

describe('nubes', () => {
  it('el cielo cubierto ronda los 6500 K y casi no depende de la altura del sol', () => {
    expect(overcastCct(45)).toBe(6500);
    expect(overcastCct(10)).toBe(6500);
    expect(overcastCct(0)).toBeGreaterThan(8000);
  });

  it('Kasten-Czeplak: sin nubes no atenúa y cubierto deja ~27%', () => {
    expect(cloudAttenuation(0)).toBeCloseTo(1, 2);
    expect(cloudAttenuation(1)).toBeCloseTo(0.27, 1);
    expect(cloudAttenuation(0.5)).toBeGreaterThan(0.9); // media nubosidad casi no atenúa
    expect(cloudAttenuation(1, true)).toBeLessThan(cloudAttenuation(1));
  });

  it('nublado enfría el color y oscurece; el efecto sobre el color es tardío', () => {
    const claro = skyLight(20, 0);
    const medio = skyLight(20, 0.5);
    const cubierto = skyLight(20, 1);
    expect(cubierto.illuminance).toBeLessThan(claro.illuminance * 0.35);
    expect(cubierto.cct).toBeGreaterThan(6000);
    expect(Math.abs(medio.cct - claro.cct)).toBeLessThan(Math.abs(cubierto.cct - claro.cct));
  });

  it('la nubosidad deducida de la radiación coincide con la que la produjo', () => {
    for (const c of [0, 0.3, 0.6, 0.9, 1]) {
      const h = 40;
      const ghi = (clearSkyIlluminance(h).total / 110) * cloudAttenuation(c);
      expect(cloudFromRadiation(ghi, h)!).toBeCloseTo(c, 1);
    }
    expect(cloudFromRadiation(100, 0.5)).toBeNull(); // sol bajo el horizonte: no hay señal
  });
});

describe('brillo', () => {
  it('es logarítmico, monótono y respeta los topes', () => {
    expect(brightnessFromIlluminance(0.001)).toBe(2);
    expect(brightnessFromIlluminance(1e6)).toBe(100);
    expect(brightnessFromIlluminance(10)).toBeCloseTo(2, 5);
    expect(brightnessFromIlluminance(10_000)).toBeCloseTo(100, 5);
    // 316 lux es la mitad de las tres décadas: tiene que caer cerca del 50%
    expect(brightnessFromIlluminance(316)).toBeGreaterThan(45);
    expect(brightnessFromIlluminance(316)).toBeLessThan(55);
    let prev = -1;
    for (let l = -3; l <= 6; l += 0.1) {
      const b = brightnessFromIlluminance(10 ** l);
      expect(b).toBeGreaterThanOrEqual(prev);
      prev = b;
    }
  });
});

describe('objetivo para la lámpara', () => {
  const cfg = DEFAULT_DAYLIGHT;

  it('al mediodía despejado da luz blanca fría y brillante', () => {
    const { target: t } = evaluate(60, 0, cfg);
    expect(t.on).toBe(true);
    expect(t.mode).toBe('white');
    expect(t.brightness).toBe(100);
    expect(t.renderedCct).toBeGreaterThan(5000);
  });

  it('la hora dorada con ventana al sol da luz cálida, y el mínimo cae con el sol a ~2°', () => {
    const dorada = evaluate(2, 0, { ...cfg, directWeight: 1 }).target;
    expect(dorada.cct).toBeLessThan(3000);
    expect(dorada.cct).toBeGreaterThan(2500);
    // Lo más cálido no es en el horizonte: ahí el haz ya está casi extinguido y manda el cielo.
    expect(evaluate(0, 0, { ...cfg, directWeight: 1 }).target.cct).toBeGreaterThan(dorada.cct);
    expect(evaluate(20, 0, { ...cfg, directWeight: 1 }).target.cct).toBeGreaterThan(dorada.cct);
  });

  // El mapeo a la lámpara se prueba con un cielo explícito: así no depende de que la
  // física llegue justo a esos valores.
  const cielo = (cct: number, illuminance = 5000): SkyLight => ({
    elevation: 10, cloudCover: 0, illuminance, clearIlluminance: illuminance, cct, phase: 'dia',
  });

  const conColor = { ...cfg, extendedColour: true };

  it('con modo color activado, un naranja bien saturado sí va como color', () => {
    const t = lightTarget(cielo(2100), conColor);
    expect(t.mode).toBe('colour');
    expect(t.renderedCct).toBe(2100);
    expect(t.hsv!.h).toBeGreaterThan(20);
    expect(t.hsv!.h).toBeLessThan(40);
  });

  // El fallo real que se vio en las lámparas: un celeste pálido en modo color queda violeta
  // y oscuro porque los canales rojo y verde se cortan antes que el azul.
  it('NUNCA manda un color casi blanco al modo color: la hora azul se resuelve en blanco', () => {
    const t = lightTarget(cielo(9000, 1000), conColor);
    expect(t.mode).toBe('white');
    expect(t.renderedCct).toBe(6500);
  });

  it('tampoco usa modo color si el brillo es demasiado bajo', () => {
    const brillante = lightTarget(cielo(2100, 5000), conColor);
    expect(brillante.mode).toBe('colour');
    const tenue = lightTarget({ ...cielo(2100), illuminance: 5000 }, { ...conColor, maxBrightness: 15, minBrightness: 10 });
    expect(tenue.mode).toBe('white');
  });

  it('con modo color desactivado (el default) todo se resuelve en el canal blanco', () => {
    expect(lightTarget(cielo(2100), cfg).mode).toBe('white');
    expect(lightTarget(cielo(9000, 1000), cfg).mode).toBe('white');
  });

  it('cuando ya está oscuro, el modo cálido gana sobre el azul del cielo', () => {
    const t = lightTarget(cielo(9000, 20), cfg);
    expect(t.nightBlend).toBeGreaterThan(0);
    expect(t.cct).toBeLessThan(9000);
    expect(lightTarget(cielo(9000, 20), { ...cfg, nightBehaviour: 'fiel' }).cct).toBe(9000);
  });

  it('sin modo color extendido recorta al rango del canal blanco', () => {
    expect(lightTarget(cielo(2100), { ...cfg, extendedColour: false }).renderedCct).toBe(2700);
    expect(lightTarget(cielo(9000), { ...cfg, extendedColour: false }).renderedCct).toBe(6500);
    expect(lightTarget(cielo(2100), { ...cfg, extendedColour: false }).mode).toBe('white');
  });

  it('el brillo acompaña al del cielo pero nunca baja de lo usable', () => {
    expect(lightTarget(cielo(5000, 20_000), cfg).brightness).toBe(100);
    // Con el perfil "ambiente" el piso es alto a propósito: es luz para un ambiente.
    const tenue = lightTarget(cielo(5000, 1), cfg).brightness;
    expect(tenue).toBeGreaterThanOrEqual(cfg.minBrightness);
    expect(tenue).toBeLessThan(100);
    const medio = lightTarget(cielo(5000, 300), cfg).brightness;
    expect(medio).toBeGreaterThan(tenue);
    expect(medio).toBeLessThan(100);
  });

  it('el perfil fiel sí deja que la lámpara se apague casi del todo', () => {
    const fiel = { ...cfg, ...BRIGHTNESS_PROFILES.fiel };
    expect(lightTarget(cielo(5000, 1), fiel).brightness).toBeLessThan(10);
    expect(lightTarget(cielo(5000, 20_000), fiel).brightness).toBe(100);
  });

  it('entra en la noche sin escalones, con cualquiera de los dos perfiles', () => {
    for (const perfil of [cfg, { ...cfg, ...BRIGHTNESS_PROFILES.fiel }]) {
      const brillos: number[] = [];
      for (let h = 2; h >= -12; h -= 0.25) brillos.push(evaluate(h, 0, perfil).target.brightness);
      for (let i = 1; i < brillos.length; i++) {
        expect(Math.abs(brillos[i] - brillos[i - 1])).toBeLessThan(6);
      }
    }
  });

  it('con el perfil fiel el brillo sí baja de forma monótona al caer el sol', () => {
    const fiel = { ...cfg, ...BRIGHTNESS_PROFILES.fiel };
    let prev = Infinity;
    for (let h = 2; h >= -12; h -= 0.25) {
      const b = evaluate(h, 0, fiel).target.brightness;
      expect(b).toBeLessThanOrEqual(prev + 0.2);
      prev = b;
    }
  });

  it('de noche queda una luz cálida y, sobre todo, con la que se puede ver', () => {
    const { target: t } = evaluate(-14, 0, cfg);
    expect(t.on).toBe(true);
    expect(t.nightBlend).toBe(1);
    expect(t.cct).toBeCloseTo(cfg.nightCct, -2);
    expect(t.brightness).toBeCloseTo(cfg.nightBrightness, 0);
    expect(t.brightness).toBeGreaterThan(40); // es iluminación de interior, tiene que servir
    expect(t.mode).toBe('white'); // el canal blanco da mucha más luz que el modo color
  });

  it('de noche, el modo fiel sigue al cielo y queda frío', () => {
    const { target: t } = evaluate(-14, 0, { ...cfg, nightBehaviour: 'fiel' });
    expect(t.cct).toBeGreaterThan(9000);
  });

  it('de noche, el modo apagar apaga', () => {
    const { target: t } = evaluate(-14, 0, { ...cfg, nightBehaviour: 'apagar' });
    expect(t.on).toBe(false);
    expect(evaluate(30, 0, { ...cfg, nightBehaviour: 'apagar' }).target.on).toBe(true);
  });
});

describe('fases del cielo', () => {
  it('clasifica según los umbrales estándar', () => {
    expect(skyPhase(30)).toBe('dia');
    expect(skyPhase(3)).toBe('dorada');
    expect(skyPhase(-3)).toBe('civil');
    expect(skyPhase(-9)).toBe('nautico');
    expect(skyPhase(-15)).toBe('astronomico');
    expect(skyPhase(-30)).toBe('noche');
  });
});

describe('continuidad del modelo', () => {
  it('la confianza en la radiación se desvanece con el sol bajo, en vez de cortarse', () => {
    expect(radiationConfidence(0)).toBe(0);
    expect(radiationConfidence(1)).toBe(0);
    expect(radiationConfidence(3)).toBeCloseTo(0.5, 5);
    expect(radiationConfidence(5)).toBe(1);
    expect(radiationConfidence(40)).toBe(1);
  });

  it('el disco solar hace que el haz aparezca de a poco', () => {
    expect(sunDiscFraction(-1)).toBe(0);
    expect(sunDiscFraction(0)).toBeCloseTo(0.5, 5);
    expect(sunDiscFraction(1)).toBe(1);
  });

  it('no hay saltos bruscos de color ni de brillo al moverse el sol', () => {
    for (const directWeight of [0, 0.5, 1]) {
      const cfg = { ...DEFAULT_DAYLIGHT, directWeight };
      let prevM = 1e6 / evaluate(-8, 0, cfg).target.cct;
      let prevB = evaluate(-8, 0, cfg).target.brightness;
      for (let h = -8; h <= 60; h += 0.05) {
        const { target } = evaluate(h, 0, cfg);
        const m = 1e6 / target.cct;
        // 0.05° de sol son unos 12 segundos de reloj.
        expect(Math.abs(m - prevM)).toBeLessThan(20);
        expect(Math.abs(target.brightness - prevB)).toBeLessThan(2);
        prevM = m;
        prevB = target.brightness;
      }
    }
  });
});

describe('rango del canal blanco configurable', () => {
  const cielo = (cct: number): SkyLight => ({
    elevation: 10, cloudCover: 0, illuminance: 5000, clearIlluminance: 5000, cct, phase: 'dia',
  });

  it('el recorte sigue al extremo cálido que se configure', () => {
    expect(lightTarget(cielo(2500), { ...DEFAULT_DAYLIGHT, whiteMinK: 2700 }).renderedCct).toBe(2700);
    expect(lightTarget(cielo(2500), { ...DEFAULT_DAYLIGHT, whiteMinK: 3000 }).renderedCct).toBe(3000);
    expect(lightTarget(cielo(2850), { ...DEFAULT_DAYLIGHT, whiteMinK: 3000 }).renderedCct).toBe(3000);
    expect(lightTarget(cielo(2850), { ...DEFAULT_DAYLIGHT, whiteMinK: 2700 }).renderedCct).toBe(2850);
  });

  it('con 3000 K de extremo cálido, el modo color arranca antes', () => {
    const cfg = { ...DEFAULT_DAYLIGHT, extendedColour: true };
    expect(lightTarget(cielo(2850), { ...cfg, whiteMinK: 2700 }).mode).toBe('white');
    expect(lightTarget(cielo(2850), { ...cfg, whiteMinK: 3000 }).mode).toBe('colour');
  });
});
