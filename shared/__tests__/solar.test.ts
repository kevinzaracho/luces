import { describe, expect, it } from 'vitest';
import { solarNoon, solarPosition, sunTimes } from '../solar.ts';

const BA = { lat: -34.65, lon: -59.43 }; // Buenos Aires (provincia)

describe('declinación solar', () => {
  it('llega a ±23.44° en los solsticios y ~0 en los equinoccios', () => {
    const dec = (iso: string) => solarPosition(new Date(iso), 0, 0).declination;
    expect(dec('2026-06-21T12:00:00Z')).toBeCloseTo(23.44, 1);
    expect(dec('2026-12-21T12:00:00Z')).toBeCloseTo(-23.44, 1);
    expect(Math.abs(dec('2026-03-20T12:00:00Z'))).toBeLessThan(0.5);
    expect(Math.abs(dec('2026-09-23T12:00:00Z'))).toBeLessThan(0.5);
  });
});

describe('ecuación del tiempo', () => {
  // Extremos conocidos: ~-14.2 min a mediados de febrero, ~+16.4 min a principios de noviembre.
  it('reproduce los extremos anuales', () => {
    const eot = (iso: string) => solarPosition(new Date(iso), 0, 0).equationOfTime;
    expect(eot('2026-02-11T12:00:00Z')).toBeCloseTo(-14.2, 0);
    expect(eot('2026-11-03T12:00:00Z')).toBeCloseTo(16.4, 0);
    expect(eot('2026-05-14T12:00:00Z')).toBeCloseTo(3.7, 0);
    expect(eot('2026-07-26T12:00:00Z')).toBeCloseTo(-6.5, 0);
  });
});

describe('mediodía solar', () => {
  it('en Greenwich cae cerca de las 12:00 UTC, desplazado por la ecuación del tiempo', () => {
    const ms = solarNoon(Date.parse('2026-04-15T00:00:00Z'), 0);
    const { equationOfTime } = solarPosition(new Date(ms), 0, 0);
    const minutesUtc = (ms % 86_400_000) / 60_000;
    expect(minutesUtc).toBeCloseTo(720 - equationOfTime, 0);
  });

  it('la elevación máxima del día coincide con 90 - |lat - declinación|', () => {
    const noon = solarNoon(Date.parse('2026-01-15T00:00:00Z'), BA.lon);
    const pos = solarPosition(new Date(noon), BA.lat, BA.lon);
    const expected = 90 - Math.abs(BA.lat - pos.declination);
    expect(pos.elevation).toBeCloseTo(expected, 0);
  });
});

describe('salida y puesta del sol', () => {
  it('la elevación geométrica en los cruces es -0.833°, y la aparente queda cerca de 0', () => {
    const t = sunTimes(new Date('2026-08-25T12:00:00Z'), BA.lat, BA.lon);
    for (const ms of [t.sunrise, t.sunset]) {
      expect(ms).not.toBeNull();
      const pos = solarPosition(new Date(ms!), BA.lat, BA.lon);
      expect(pos.elevationGeometric).toBeCloseTo(-0.833, 1);
      // Visto desde la Tierra el disco aparece justo sobre el horizonte.
      expect(Math.abs(pos.elevation)).toBeLessThan(0.5);
    }
  });

  it('los crepúsculos quedan ordenados y con las elevaciones correctas', () => {
    const t = sunTimes(new Date('2026-08-25T12:00:00Z'), BA.lat, BA.lon);
    const el = (ms: number | null) => solarPosition(new Date(ms!), BA.lat, BA.lon).elevationGeometric;
    expect(el(t.civilDawn)).toBeCloseTo(-6, 1);
    expect(el(t.nauticalDawn)).toBeCloseTo(-12, 1);
    expect(el(t.astronomicalDawn)).toBeCloseTo(-18, 1);
    expect(el(t.goldenMorning)).toBeCloseTo(6, 1);
    expect(t.astronomicalDawn!).toBeLessThan(t.nauticalDawn!);
    expect(t.nauticalDawn!).toBeLessThan(t.civilDawn!);
    expect(t.civilDawn!).toBeLessThan(t.sunrise!);
    expect(t.sunrise!).toBeLessThan(t.goldenMorning!);
    expect(t.goldenMorning!).toBeLessThan(t.solarNoon);
    expect(t.solarNoon).toBeLessThan(t.goldenEvening!);
    expect(t.sunset!).toBeLessThan(t.civilDusk!);
    expect(t.civilDusk!).toBeLessThan(t.astronomicalDusk!);
  });

  it('en verano austral el día es más largo que en invierno', () => {
    const len = (iso: string) => {
      const t = sunTimes(new Date(iso), BA.lat, BA.lon);
      return (t.sunset! - t.sunrise!) / 3_600_000;
    };
    const verano = len('2026-12-21T12:00:00Z');
    const invierno = len('2026-06-21T12:00:00Z');
    expect(verano).toBeGreaterThan(14);
    expect(invierno).toBeLessThan(10);
    expect(verano).toBeGreaterThan(invierno);
  });

  it('maneja la noche polar y el sol de medianoche sin romperse', () => {
    const polar = sunTimes(new Date('2026-12-21T12:00:00Z'), 78.9, 11.9); // Svalbard, noche polar
    expect(polar.sunrise).toBeNull();
    expect(polar.sunset).toBeNull();
    const verano = sunTimes(new Date('2026-06-21T12:00:00Z'), 78.9, 11.9); // sol de medianoche
    expect(verano.sunrise).toBeNull();
    expect(solarPosition(new Date('2026-06-21T00:00:00Z'), 78.9, 11.9).elevation).toBeGreaterThan(0);
  });
});

describe('azimut', () => {
  it('a mediodía apunta al norte en el hemisferio sur y al sur en el norte', () => {
    const noonBA = solarNoon(Date.parse('2026-06-21T00:00:00Z'), BA.lon);
    expect(solarPosition(new Date(noonBA), BA.lat, BA.lon).azimuth).toBeCloseTo(0, 0);
    const noonMadrid = solarNoon(Date.parse('2026-06-21T00:00:00Z'), -3.7);
    expect(solarPosition(new Date(noonMadrid), 40.4, -3.7).azimuth).toBeCloseTo(180, 0);
  });

  it('en verano boreal el sol sale por el noreste y se pone por el noroeste', () => {
    const t = sunTimes(new Date('2026-06-21T12:00:00Z'), 40.4, -3.7);
    const salida = solarPosition(new Date(t.sunrise!), 40.4, -3.7).azimuth;
    const puesta = solarPosition(new Date(t.sunset!), 40.4, -3.7).azimuth;
    expect(salida).toBeGreaterThan(45);
    expect(salida).toBeLessThan(90);
    expect(puesta).toBeGreaterThan(270);
    expect(puesta).toBeLessThan(315);
    expect(salida + puesta).toBeCloseTo(360, 0);
  });
});

describe('validación contra referencia externa (Open-Meteo, mismas coordenadas)', () => {
  // Valores publicados por Open-Meteo en UTC para -34.65/-59.43.
  const casos = [
    { dia: '2026-08-25', sunrise: '2026-08-25T10:25Z', sunset: '2026-08-25T21:34Z' },
    { dia: '2026-08-26', sunrise: '2026-08-26T10:23Z', sunset: '2026-08-26T21:34Z' },
    { dia: '2026-08-27', sunrise: '2026-08-27T10:22Z', sunset: '2026-08-27T21:35Z' },
  ];
  // La referencia viene redondeada al minuto, así que el desfase absoluto tolerado es 2 min.
  it.each(casos)('$dia coincide dentro de 2 minutos', ({ dia, sunrise, sunset }) => {
    const t = sunTimes(new Date(`${dia}T12:00:00Z`), BA.lat, BA.lon);
    const difMin = (a: number, b: string) => Math.abs(a - Date.parse(b)) / 60_000;
    expect(difMin(t.sunrise!, sunrise)).toBeLessThan(2);
    expect(difMin(t.sunset!, sunset)).toBeLessThan(2);
  });

  // Chequeo más estricto y sin sesgo de redondeo: el LARGO del día. Detecta que la
  // refracción no se aplique dos veces (ese bug alargaba el día ~2.4 min).
  it.each(casos)('$dia tiene el mismo largo de día (±40 s)', ({ dia, sunrise, sunset }) => {
    const t = sunTimes(new Date(`${dia}T12:00:00Z`), BA.lat, BA.lon);
    const mio = (t.sunset! - t.sunrise!) / 1000;
    const ref = (Date.parse(sunset) - Date.parse(sunrise)) / 1000;
    expect(Math.abs(mio - ref)).toBeLessThan(40);
  });
});
