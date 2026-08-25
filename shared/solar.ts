/**
 * Posición solar — algoritmo NOAA (Solar Calculator), precisión ~0.01° para años 1900-2100.
 * Todo se calcula en UTC a partir de un timestamp; la zona horaria sólo importa para mostrar.
 * Referencia: NOAA Global Monitoring Laboratory, Solar Calculation Details.
 */

const RAD = Math.PI / 180;
const DEG = 180 / Math.PI;

export type SolarPosition = {
  /** Elevación aparente en grados (geométrica + refracción atmosférica). */
  elevation: number;
  /** Elevación geométrica, sin refracción: la que usan los umbrales de orto/ocaso y crepúsculos. */
  elevationGeometric: number;
  /** Azimut en grados desde el norte, sentido horario (0 N, 90 E, 180 S, 270 O). */
  azimuth: number;
  /** Declinación solar en grados. */
  declination: number;
  /** Ecuación del tiempo en minutos. */
  equationOfTime: number;
};

function julianDay(date: Date): number {
  return date.getTime() / 86_400_000 + 2440587.5;
}

function julianCentury(jd: number): number {
  return (jd - 2451545) / 36525;
}

/** Refracción atmosférica aproximada (NOAA), en grados, para una elevación geométrica. */
function refraction(elevation: number): number {
  if (elevation > 85) return 0;
  const te = Math.tan(elevation * RAD);
  let r: number;
  if (elevation > 5) r = 58.1 / te - 0.07 / te ** 3 + 0.000086 / te ** 5;
  else if (elevation > -0.575) r = 1735 + elevation * (-518.2 + elevation * (103.4 + elevation * (-12.79 + elevation * 0.711)));
  else r = -20.772 / te;
  return r / 3600;
}

type SolarBase = { declination: number; equationOfTime: number; apparentLongitude: number; obliquity: number };

function solarBase(t: number): SolarBase {
  const l0 = (280.46646 + t * (36000.76983 + t * 0.0003032)) % 360;
  const m = 357.52911 + t * (35999.05029 - 0.0001537 * t);
  const e = 0.016708634 - t * (0.000042037 + 0.0000001267 * t);
  const c =
    Math.sin(m * RAD) * (1.914602 - t * (0.004817 + 0.000014 * t)) +
    Math.sin(2 * m * RAD) * (0.019993 - 0.000101 * t) +
    Math.sin(3 * m * RAD) * 0.000289;
  const trueLong = l0 + c;
  const omega = 125.04 - 1934.136 * t;
  const apparentLongitude = trueLong - 0.00569 - 0.00478 * Math.sin(omega * RAD);
  const seconds = 21.448 - t * (46.815 + t * (0.00059 - t * 0.001813));
  const e0 = 23 + (26 + seconds / 60) / 60;
  const obliquity = e0 + 0.00256 * Math.cos(omega * RAD);
  const declination = Math.asin(Math.sin(obliquity * RAD) * Math.sin(apparentLongitude * RAD)) * DEG;

  const y = Math.tan((obliquity / 2) * RAD) ** 2;
  const eqTime =
    4 *
    DEG *
    (y * Math.sin(2 * l0 * RAD) -
      2 * e * Math.sin(m * RAD) +
      4 * e * y * Math.sin(m * RAD) * Math.cos(2 * l0 * RAD) -
      0.5 * y * y * Math.sin(4 * l0 * RAD) -
      1.25 * e * e * Math.sin(2 * m * RAD));

  return { declination, equationOfTime: eqTime, apparentLongitude, obliquity };
}

export function solarPosition(date: Date, lat: number, lon: number): SolarPosition {
  const t = julianCentury(julianDay(date));
  const { declination, equationOfTime } = solarBase(t);

  const minutesUtc = (date.getTime() / 60_000) % 1440;
  const trueSolarTime = (minutesUtc + equationOfTime + 4 * lon + 1440) % 1440;
  const hourAngle = trueSolarTime / 4 - 180;

  const latR = lat * RAD;
  const decR = declination * RAD;
  const haR = hourAngle * RAD;
  const cosZenith = Math.sin(latR) * Math.sin(decR) + Math.cos(latR) * Math.cos(decR) * Math.cos(haR);
  const zenith = Math.acos(Math.min(1, Math.max(-1, cosZenith))) * DEG;
  const elevationGeom = 90 - zenith;

  // Convención NOAA: el arco-coseno se mide desde el sur y se rota 180° para
  // referirlo al norte (por eso el +180 / 540-A según el lado del meridiano).
  let azimuth: number;
  const denom = Math.cos(latR) * Math.sin(zenith * RAD);
  if (Math.abs(denom) > 1e-9) {
    const cosAz = (Math.sin(latR) * Math.cos(zenith * RAD) - Math.sin(decR)) / denom;
    const a = Math.acos(Math.min(1, Math.max(-1, cosAz))) * DEG;
    azimuth = hourAngle > 0 ? (a + 180) % 360 : (540 - a) % 360;
  } else {
    azimuth = lat > 0 ? 180 : 0;
  }

  return {
    elevation: elevationGeom + refraction(elevationGeom),
    elevationGeometric: elevationGeom,
    azimuth,
    declination,
    equationOfTime,
  };
}

/** Hora UTC (ms) del cruce de una elevación dada; null si no ocurre ese día (sol de medianoche / noche polar). */
function crossingTime(dayStartUtc: number, lat: number, lon: number, targetElevation: number, morning: boolean): number | null {
  // Bisección sobre la elevación GEOMÉTRICA: los umbrales estándar (-0.833° para el orto/ocaso,
  // -6/-12/-18° para los crepúsculos) ya llevan la refracción incorporada; aplicarla otra vez
  // alargaría el día unos 2 minutos.
  const el = (ms: number) => solarPosition(new Date(ms), lat, lon).elevationGeometric - targetElevation;
  const noonMs = solarNoon(dayStartUtc, lon);
  const [a, b] = morning ? [noonMs - 12 * 3600_000, noonMs] : [noonMs, noonMs + 12 * 3600_000];
  let fa = el(a);
  let fb = el(b);
  if (fa === 0) return a;
  if (fb === 0) return b;
  if (fa > 0 === fb > 0) return null;
  let lo = a;
  let hi = b;
  for (let i = 0; i < 40; i++) {
    const mid = (lo + hi) / 2;
    const fm = el(mid);
    if (fm > 0 === fa > 0) {
      lo = mid;
      fa = fm;
    } else {
      hi = mid;
      fb = fm;
    }
  }
  return (lo + hi) / 2;
}

/** Mediodía solar (ms UTC) del día que contiene dayStartUtc. */
export function solarNoon(refMs: number, lon: number): number {
  const day = Math.floor(refMs / 86_400_000) * 86_400_000;
  const t = julianCentury(julianDay(new Date(day + 43_200_000)));
  const { equationOfTime } = solarBase(t);
  return day + (720 - 4 * lon - equationOfTime) * 60_000;
}

export type SunTimes = {
  sunrise: number | null;
  sunset: number | null;
  solarNoon: number;
  /** Fin del crepúsculo civil por la mañana / comienzo por la tarde (-6°). */
  civilDawn: number | null;
  civilDusk: number | null;
  /** Crepúsculo náutico (-12°) y astronómico (-18°). */
  nauticalDawn: number | null;
  nauticalDusk: number | null;
  astronomicalDawn: number | null;
  astronomicalDusk: number | null;
  /** Hora dorada: el sol cruza los 6°. */
  goldenMorning: number | null;
  goldenEvening: number | null;
};

/** Orto/ocaso: centro del disco a -0.833° geométricos (34' de refracción estándar + 16' de radio solar). */
export const SUNRISE_ELEVATION = -0.833;

export function sunTimes(refDate: Date, lat: number, lon: number): SunTimes {
  const ms = refDate.getTime();
  const noon = solarNoon(ms, lon);
  const at = (elev: number, morning: boolean) => crossingTime(ms, lat, lon, elev, morning);
  return {
    solarNoon: noon,
    sunrise: at(SUNRISE_ELEVATION, true),
    sunset: at(SUNRISE_ELEVATION, false),
    civilDawn: at(-6, true),
    civilDusk: at(-6, false),
    nauticalDawn: at(-12, true),
    nauticalDusk: at(-12, false),
    astronomicalDawn: at(-18, true),
    astronomicalDusk: at(-18, false),
    goldenMorning: at(6, true),
    goldenEvening: at(6, false),
  };
}
