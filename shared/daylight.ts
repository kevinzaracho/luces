/**
 * Modelo de luz natural: de la posición del sol + nubosidad a "cómo se ve la luz afuera".
 *
 * Iluminancia: modelo ATMOS de Janiczek & DeYoung (1987), USNO Circular 171. Una sola
 * expresión continua de +90° a -18° que además separa el haz directo de la luz difusa
 * del cielo, que es justo lo que hace falta para mezclar la temperatura de color.
 *
 * Temperatura de color: el haz directo se enrojece al bajar el sol (Rayleigh), pero la luz
 * GLOBAL (sol + cielo) se vuelve más AZUL, porque cerca del horizonte casi toda la luz que
 * llega es cielo difuso (Peyvandi et al., JOSA A 33(6):1049, 2016). Un ambiente con ventana
 * queda en el medio: se mezcla con el peso `directWeight`.
 *
 * Nubes: atenúan la iluminancia según Kasten & Czeplak (1980) y llevan la temperatura de
 * color a ~6500 K de forma casi independiente de la altura del sol (Lee & Hernández-Andrés,
 * Appl. Opt. 44(27):5712, 2005).
 *
 * Todas las interpolaciones de temperatura de color se hacen en MIRED (10^6/K), que es la
 * escala perceptualmente uniforme; interpolar en kelvin deforma los tonos cálidos.
 */

import { cctToHsv } from './cct.ts';
import type { Hsv } from './colour.ts';

const RAD = Math.PI / 180;

/** Luz de estrellas y luminiscencia atmosférica: piso absoluto de iluminancia. */
export const STARLIGHT_LUX = 0.0005;

export type Illuminance = {
  total: number;
  direct: number;
  diffuse: number;
  /** Haz solar con incidencia normal (sin proyectar sobre ninguna superficie). */
  beamNormal: number;
};

/** Radio aparente del disco solar. Entre -0.27° y +0.27° el sol está saliendo: el haz aparece de a poco. */
export const SUN_DISC_RADIUS = 0.27;

/** Fracción del disco solar por encima del horizonte, 0 a 1. Evita que el haz se prenda de golpe. */
export function sunDiscFraction(elevationDeg: number): number {
  return Math.min(1, Math.max(0, (elevationDeg + SUN_DISC_RADIUS) / (2 * SUN_DISC_RADIUS)));
}

/**
 * Iluminancia horizontal con cielo despejado, en lux, separada en haz directo y difusa.
 * Válida desde el cenit hasta el crepúsculo astronómico.
 */
export function clearSkyIlluminance(elevationDeg: number): Illuminance {
  const X = 753.66156; // radio terrestre / altura de escala
  const h = elevationDeg * RAD;
  const u = Math.sin(h);
  const s = Math.asin((X * Math.cos(h)) / (X + 1));
  const airMass = X * (Math.cos(s) - u) + Math.cos(s);
  const extinction = Math.exp(-0.21 * airMass);
  const direct = extinction * Math.max(u, 0);
  const diffuse = 0.0289 * Math.exp(-0.042 * airMass) * (1 + ((elevationDeg + 90) * u) / 57.29577951);
  const scale = 133775;
  return {
    direct: Math.max(0, direct * scale),
    diffuse: Math.max(0, diffuse * scale),
    total: Math.max(0, (direct + Math.max(0, diffuse)) * scale),
    beamNormal: extinction * scale,
  };
}

type Anchor = [elevation: number, value: number];

/** Interpolación lineal sobre una tabla ordenada de mayor a menor elevación. */
function interpolate(table: Anchor[], h: number): number {
  if (h >= table[0][0]) return table[0][1];
  const last = table[table.length - 1];
  if (h <= last[0]) return last[1];
  for (let i = 1; i < table.length; i++) {
    const [h1, v1] = table[i];
    if (h >= h1) {
      const [h0, v0] = table[i - 1];
      const t = (h - h1) / (h0 - h1);
      return v1 + (v0 - v1) * t;
    }
  }
  return last[1];
}

const mired = (kelvin: number) => 1e6 / kelvin;
const kelvin = (mired: number) => 1e6 / mired;

/**
 * Temperatura de color del haz solar directo. Baja al acercarse al horizonte por dispersión
 * de Rayleigh: a 2° de altura ya está en ~2080 K (el naranja del amanecer).
 */
const DIRECT_CCT: Anchor[] = [
  [90, 5564], [60, 5479], [45, 5344], [30, 5069], [20, 4705], [15, 4400],
  [10, 3925], [5, 3075], [4, 2811], [3, 2489], [2, 2082], [1, 1548], [0, 1400],
];

/**
 * Temperatura de color de la luz difusa del cielo despejado. Mínimo cerca de los 10° y
 * sube hacia el crepúsculo: es el azul de la hora azul.
 */
const SKY_CCT: Anchor[] = [
  [90, 12671], [60, 12122], [45, 11899], [30, 11526], [20, 11099], [15, 10908],
  [10, 10692], [5, 10799], [4, 10962], [3, 11129], [2, 11300], [1, 11592], [0, 11900],
  [-2, 12800], [-4, 13600], [-6, 14500], [-12, 15500], [-18, 16000],
];

export function directBeamCct(elevationDeg: number): number {
  return interpolate(DIRECT_CCT, elevationDeg);
}

export function skyDiffuseCct(elevationDeg: number): number {
  return interpolate(SKY_CCT, elevationDeg);
}

/**
 * Temperatura de color de la luz global (horizontal): mezcla del haz y del cielo pesada por
 * cuánta luz aporta cada uno. Cerca del horizonte el cielo domina, así que sube.
 */
export function globalCct(elevationDeg: number): number {
  const { direct, diffuse } = clearSkyIlluminance(elevationDeg);
  const total = direct + diffuse;
  if (total <= 0) return skyDiffuseCct(elevationDeg);
  const fDirect = direct / total;
  const m = fDirect * mired(directBeamCct(elevationDeg)) + (1 - fDirect) * mired(skyDiffuseCct(elevationDeg));
  return kelvin(m);
}

/**
 * Temperatura de color que entra por una ventana VERTICAL orientada al sol.
 *
 * Es la clave de por qué un atardecer se ve dorado adentro y no azul: una superficie
 * horizontal recibe el haz con incidencia rasante (∝ sen h) y por eso al ras del horizonte
 * casi toda su luz es cielo difuso; una ventana vertical lo recibe casi de frente (∝ cos h),
 * así que el haz —que a esa altura está bien rojo— sigue mandando. Cuando el sol se esconde
 * el haz vale 0 y esto converge solo a la luz del cielo.
 */
export function windowCct(elevationDeg: number): number {
  const { diffuse, beamNormal } = clearSkyIlluminance(elevationDeg);
  // El disco tarda ~0.54° en asomar entero: sin esa rampa el haz se encendería de golpe
  // y la lámpara pegaría un salto de color de varios miles de kelvin en segundos.
  const vDirect = beamNormal * Math.cos(elevationDeg * RAD) * sunDiscFraction(elevationDeg);
  const vDiffuse = 0.5 * diffuse; // una pared ve la mitad de la bóveda celeste
  const total = vDirect + vDiffuse;
  if (total <= 0) return skyDiffuseCct(elevationDeg);
  const f = vDirect / total;
  return kelvin(f * mired(directBeamCct(elevationDeg)) + (1 - f) * mired(skyDiffuseCct(elevationDeg)));
}

/**
 * Temperatura de color del cielo despejado tal como se percibe adentro.
 * `directWeight` dice cuánto sol directo entra:
 *   0   = ventana sin sol directo (luz global pura: los atardeceres se ponen azules)
 *   0.5 = equilibrado, se lee como "hora dorada" sin irse al azul
 *   1   = ventana de cara al sol
 */
export function clearSkyCct(elevationDeg: number, directWeight = 0.5): number {
  const w = Math.min(1, Math.max(0, directWeight));
  const m = w * mired(windowCct(elevationDeg)) + (1 - w) * mired(globalCct(elevationDeg));
  return kelvin(m);
}

/** Cielo totalmente cubierto: ~6500 K, casi independiente de la altura del sol, más azul cerca del horizonte. */
export function overcastCct(elevationDeg: number): number {
  return 6500 + 2800 * Math.min(1, Math.max(0, (8 - elevationDeg) / 8));
}

/**
 * Atenuación por nubes (Kasten & Czeplak, 1980): G/G_despejado = 1 - 0.75·(N/8)^3.4.
 * La relación está medida sobre irradiancia; en lux atenúa ~7% menos porque la eficacia
 * luminosa sube con cielo cubierto, así que el piso con cielo tapado queda en 0.25·1.07.
 * Escrita como 1 - (1-piso)·c^3.4 para que valga exactamente 1 sin nubes y sea invertible.
 */
const OVERCAST_FLOOR = 0.25 * 1.07;
const OVERCAST_FLOOR_HEAVY = 0.1 * 1.07; // estratos oscuros (divisor de la USNO Circular 171)

export function cloudAttenuation(cloudFraction: number, heavy = false): number {
  const c = Math.min(1, Math.max(0, cloudFraction));
  const floor = heavy ? OVERCAST_FLOOR_HEAVY : OVERCAST_FLOOR;
  return 1 - (1 - floor) * c ** 3.4;
}

/** Inversa de cloudAttenuation: de cuánta luz llega a qué fracción de nubes lo explica. */
export function cloudFromAttenuation(attenuation: number, heavy = false): number {
  const floor = heavy ? OVERCAST_FLOOR_HEAVY : OVERCAST_FLOOR;
  const a = Math.min(1, Math.max(floor, attenuation));
  return Math.min(1, Math.max(0, ((1 - a) / (1 - floor)) ** (1 / 3.4)));
}

export type SkyPhase = 'noche' | 'astronomico' | 'nautico' | 'civil' | 'dorada' | 'dia';

export function skyPhase(elevationDeg: number): SkyPhase {
  if (elevationDeg > 6) return 'dia';
  if (elevationDeg > -0.833) return 'dorada';
  if (elevationDeg > -6) return 'civil';
  if (elevationDeg > -12) return 'nautico';
  if (elevationDeg > -18) return 'astronomico';
  return 'noche';
}

export const PHASE_LABEL: Record<SkyPhase, string> = {
  dia: 'Día',
  dorada: 'Hora dorada',
  civil: 'Crepúsculo',
  nautico: 'Hora azul',
  astronomico: 'Casi de noche',
  noche: 'Noche',
};

export type SkyLight = {
  elevation: number;
  cloudCover: number;
  /** Lux horizontales estimados afuera, con nubes. */
  illuminance: number;
  /** Lo mismo pero con cielo despejado, para comparar. */
  clearIlluminance: number;
  cct: number;
  phase: SkyPhase;
};

export type SkyOptions = { directWeight?: number; heavyClouds?: boolean };

/** Estado de la luz exterior para una altura solar y una nubosidad dadas. */
export function skyLight(elevationDeg: number, cloudCover: number, opts: SkyOptions = {}): SkyLight {
  const c = Math.min(1, Math.max(0, cloudCover));
  const clear = clearSkyIlluminance(elevationDeg);
  const clearTotal = clear.total + STARLIGHT_LUX;
  const illuminance = clear.total * cloudAttenuation(c, opts.heavyClouds) + STARLIGHT_LUX;

  // La nubosidad tapa el sol de golpe, no de a poco: hasta que no está casi cubierto,
  // el disco solar sigue mandando el color. Por eso el peso va al cuadrado.
  const w = c * c;
  const m = (1 - w) * mired(clearSkyCct(elevationDeg, opts.directWeight)) + w * mired(overcastCct(elevationDeg));
  const cct = Math.min(10000, kelvin(m));

  return { elevation: elevationDeg, cloudCover: c, illuminance, clearIlluminance: clearTotal, cct, phase: skyPhase(elevationDeg) };
}

export type BrightnessMapping = { minPct: number; maxPct: number; luxMin: number; luxMax: number };

export const DEFAULT_BRIGHTNESS: BrightnessMapping = { minPct: 2, maxPct: 100, luxMin: 10, luxMax: 10_000 };

/**
 * Lux de afuera → brillo de la lámpara. Logarítmico (Weber-Fechner): el ojo se re-adapta a
 * lo largo de las seis décadas que hay entre la noche y el mediodía, así que el logaritmo
 * es la escala pareja, no una raíz cúbica. Sólo interesan las ~3 décadas centrales: una
 * lámpara no puede competir con 100.000 lux.
 */
export function brightnessFromIlluminance(lux: number, map: BrightnessMapping = DEFAULT_BRIGHTNESS): number {
  const { minPct, maxPct, luxMin, luxMax } = map;
  const l = Math.max(1e-6, lux);
  const t = (Math.log10(l) - Math.log10(luxMin)) / (Math.log10(luxMax) - Math.log10(luxMin));
  return minPct + (maxPct - minPct) * Math.min(1, Math.max(0, t));
}

// ---------------------------------------------------------------------------
// De la luz de afuera a lo que tiene que hacer la lámpara
// ---------------------------------------------------------------------------

/**
 * Rango del canal blanco. Es el dato menos confiable de todo el modelo: el DP de temperatura
 * es un 0-1000 abstracto y cada fabricante lo mapea a los kelvin que quiere. La publicación de
 * estos focos dice 3000-6500 K, pero los genéricos de esta clase suelen ser 2700-6500 K.
 * Sin un colorímetro no hay forma de saberlo, así que es configurable: sólo cambia el número
 * que se muestra y dónde cae el corte hacia el modo color, no la luz que sale.
 */
export const WHITE_MIN_K = 2700;
export const WHITE_MAX_K = 6500;

/**
 * El modo color de estos focos usa sólo los LEDs de color: da bastante menos luz que el
 * canal blanco y, con saturación o brillo bajos, el PWM de los canales rojo y verde se corta
 * antes que el del azul y el resultado vira a violeta. Sólo se usa modo color cuando el color
 * es lo bastante saturado y hay brillo suficiente como para que valga la pena.
 */
export const COLOUR_MIN_SATURATION = 0.35;
export const COLOUR_MIN_BRIGHTNESS = 20;

export type NightBehaviour = 'apagar' | 'calido' | 'fiel';

/**
 * Qué significa "seguir al exterior" para el brillo:
 *  ambiente = el color sigue al cielo, pero el brillo se queda en un rango usable
 *  fiel     = el brillo también sigue a la luz de afuera (bonito, pero de noche casi no ilumina)
 */
export type BrightnessProfile = 'ambiente' | 'fiel';

export const BRIGHTNESS_PROFILES: Record<BrightnessProfile, { minBrightness: number; nightBrightness: number; luxMin: number; luxMax: number; nightLux: number }> = {
  // El nightLux más alto de "ambiente" adelanta el pase a luz cálida para que el rato de
  // luz fría de la hora azul no caiga justo cuando uno está usando el cuarto.
  ambiente: { minBrightness: 45, nightBrightness: 60, luxMin: 30, luxMax: 8000, nightLux: 15 },
  fiel: { minBrightness: 2, nightBrightness: 4, luxMin: 10, luxMax: 10_000, nightLux: 3 },
};

export type DaylightConfig = {
  /** Sube cuando cambian los valores por defecto de forma que conviene re-aplicar. */
  version: number;
  latitude: number;
  longitude: number;
  placeName: string;
  timezone: string;
  /** Cuánto sol directo entra: 0 sin sol directo, 0.5 equilibrado, 1 ventana de cara al sol. */
  directWeight: number;
  useClouds: boolean;
  heavyClouds: boolean;
  /** Permitir modo color para amaneceres (<2700 K) y horas azules (>6500 K). */
  extendedColour: boolean;
  minBrightness: number;
  maxBrightness: number;
  luxMin: number;
  luxMax: number;
  nightBehaviour: NightBehaviour;
  nightCct: number;
  nightBrightness: number;
  /** Iluminancia exterior por debajo de la cual se considera de noche (lux). */
  nightLux: number;
  /** Kelvin reales que corresponden al extremo cálido y frío del canal blanco. */
  whiteMinK: number;
  whiteMaxK: number;
  intervalSec: number;
  transitionMs: number;
};

export const DAYLIGHT_CONFIG_VERSION = 2;

export const DEFAULT_DAYLIGHT: DaylightConfig = {
  version: DAYLIGHT_CONFIG_VERSION,
  latitude: -34.65,
  longitude: -59.43,
  placeName: 'Mercedes, Buenos Aires',
  timezone: 'America/Argentina/Buenos_Aires',
  directWeight: 0.5,
  useClouds: true,
  heavyClouds: false,
  extendedColour: false,
  minBrightness: BRIGHTNESS_PROFILES.ambiente.minBrightness,
  maxBrightness: 100,
  luxMin: BRIGHTNESS_PROFILES.ambiente.luxMin,
  luxMax: BRIGHTNESS_PROFILES.ambiente.luxMax,
  nightBehaviour: 'calido',
  nightCct: 2700,
  nightBrightness: BRIGHTNESS_PROFILES.ambiente.nightBrightness,
  nightLux: BRIGHTNESS_PROFILES.ambiente.nightLux,
  whiteMinK: WHITE_MIN_K,
  whiteMaxK: WHITE_MAX_K,
  intervalSec: 45,
  transitionMs: 20_000,
};

export type LightTarget = {
  on: boolean;
  mode: 'white' | 'colour';
  /** Temperatura de color buscada, antes de recortar al rango de la lámpara. */
  cct: number;
  /** La que realmente puede dar la lámpara. */
  renderedCct: number;
  brightness: number;
  hsv: Hsv | null;
  /** 0 = pleno día, 1 = noche cerrada. */
  nightBlend: number;
};

/**
 * Convierte el estado del cielo en lo que hay que mandarle a la lámpara.
 * La entrada a la noche se hace con una rampa sobre el logaritmo de la iluminancia,
 * no con un salto: un corte seco al cruzar un umbral es el defecto más reportado
 * en las implementaciones existentes.
 */
export function lightTarget(sky: SkyLight, cfg: DaylightConfig): LightTarget {
  const { nightLux } = cfg;
  const lux = Math.max(STARLIGHT_LUX, sky.illuminance);
  // Rampa ancha (de ~20x a ~1/2x el umbral) para que el paso a la luz nocturna dure
  // varios minutos y no un instante.
  const hi = Math.log10(nightLux * 20);
  const lo = Math.log10(nightLux / 2);
  const nightBlend = Math.min(1, Math.max(0, (hi - Math.log10(lux)) / (hi - lo)));

  const dayBrightness = brightnessFromIlluminance(lux, {
    minPct: cfg.minBrightness,
    maxPct: cfg.maxBrightness,
    luxMin: cfg.luxMin,
    luxMax: cfg.luxMax,
  });

  let cct = sky.cct;
  let brightness = dayBrightness;

  if (cfg.nightBehaviour === 'calido') {
    cct = kelvin((1 - nightBlend) * mired(sky.cct) + nightBlend * mired(cfg.nightCct));
    brightness = (1 - nightBlend) * dayBrightness + nightBlend * cfg.nightBrightness;
  } else if (cfg.nightBehaviour === 'apagar') {
    brightness = (1 - nightBlend) * dayBrightness + nightBlend * cfg.minBrightness;
  }

  const on = !(cfg.nightBehaviour === 'apagar' && nightBlend >= 1);

  const whiteMin = cfg.whiteMinK ?? WHITE_MIN_K;
  const whiteMax = cfg.whiteMaxK ?? WHITE_MAX_K;
  let mode: 'white' | 'colour' = 'white';
  let hsv: Hsv | null = null;
  let renderedCct = Math.min(whiteMax, Math.max(whiteMin, cct));
  if (cfg.extendedColour && (cct < whiteMin || cct > whiteMax)) {
    const candidate = cctToHsv(cct, cct >= 4000);
    if (candidate.s >= COLOUR_MIN_SATURATION && brightness >= COLOUR_MIN_BRIGHTNESS) {
      mode = 'colour';
      renderedCct = cct;
      hsv = { ...candidate, v: Math.max(0.01, brightness / 100) };
    }
  }

  return { on, mode, cct, renderedCct, brightness: Math.round(brightness * 10) / 10, hsv, nightBlend };
}

/**
 * Nubosidad efectiva a partir de la radiación pronosticada, que es una señal mucho mejor
 * que el porcentaje de nubes (ya integra qué tan espeso está). Se invierte Kasten-Czeplak
 * para obtener la fracción de nubes equivalente y que color y brillo usen la misma variable.
 */
export function cloudFromRadiation(shortwave: number, elevationDeg: number): number | null {
  if (!(shortwave >= 0) || elevationDeg < 1) return null;
  const clearGhi = clearSkyIlluminance(elevationDeg).total / 110; // lux → W/m² con eficacia ~110 lm/W
  if (clearGhi < 5) return null;
  return cloudFromAttenuation(shortwave / clearGhi);
}


/**
 * Cuánto confiar en la nubosidad deducida de la radiación. Con el sol bajo la señal se
 * vuelve ruidosa, así que se desvanece hacia el pronóstico en vez de cambiar de golpe:
 * saltar de una fuente a la otra produce un escalón de luz bien visible al anochecer.
 */
export function radiationConfidence(elevationDeg: number): number {
  return Math.min(1, Math.max(0, (elevationDeg - 1) / 4));
}

/** Evalúa cielo y objetivo de la lámpara en un solo paso, con la misma configuración. */
export function evaluate(elevationDeg: number, cloudCover: number, cfg: DaylightConfig): { sky: SkyLight; target: LightTarget } {
  const sky = skyLight(elevationDeg, cfg.useClouds ? cloudCover : 0, {
    directWeight: cfg.directWeight,
    heavyClouds: cfg.heavyClouds,
  });
  return { sky, target: lightTarget(sky, cfg) };
}
