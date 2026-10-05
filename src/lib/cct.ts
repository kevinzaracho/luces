/**
 * Temperatura de color correlacionada (CCT) → color.
 *
 * Se usa para los tonos que la lámpara no puede dar en modo blanco: su canal blanco
 * llega hasta 2700 K, pero un amanecer real anda por 1800-2200 K, así que ese tramo
 * se reproduce en modo color mezclando RGB.
 *
 * Locus de Planck: aproximación cúbica de Kim et al. (1667–25000 K).
 * Locus de luz de día (serie D de la CIE): para el cielo, válido de 4000 a 25000 K.
 */
import { rgbToHsv, type Hsv } from './colour.ts';

export type Xy = { x: number; y: number };

/** Cromaticidad del cuerpo negro a temperatura T (K). Kim et al., 1667–25000 K. */
export function planckianXy(cct: number): Xy {
  const t = Math.min(25000, Math.max(1667, cct));
  const t2 = t * t;
  const t3 = t2 * t;
  const x =
    t <= 4000
      ? -0.2661239e9 / t3 - 0.2343589e6 / t2 + 0.8776956e3 / t + 0.17991
      : -3.0258469e9 / t3 + 2.1070379e6 / t2 + 0.2226347e3 / t + 0.24039;
  const x2 = x * x;
  const x3 = x2 * x;
  const y =
    t <= 2222
      ? -1.1063814 * x3 - 1.3481102 * x2 + 2.18555832 * x - 0.20219683
      : t <= 4000
        ? -0.9549476 * x3 - 1.37418593 * x2 + 2.09137015 * x - 0.16748867
        : 3.081758 * x3 - 5.8733867 * x2 + 3.75112997 * x - 0.37001483;
  return { x, y };
}

/** Cromaticidad de la luz de día CIE (serie D). Válida 4000–25000 K: es el color del cielo, más verde-azul que un cuerpo negro. */
export function daylightXy(cct: number): Xy {
  const t = Math.min(25000, Math.max(4000, cct));
  const t2 = t * t;
  const t3 = t2 * t;
  const x =
    t <= 7000
      ? 0.244063 + 0.09911e3 / t + 2.9678e6 / t2 - 4.607e9 / t3
      : 0.23704 + 0.24748e3 / t + 1.9018e6 / t2 - 2.0064e9 / t3;
  const y = -3 * x * x + 2.87 * x - 0.275;
  return { x, y };
}

/** xyY → XYZ (Y = luminancia relativa). */
export function xyToXyz({ x, y }: Xy, luminance = 1): [number, number, number] {
  if (y <= 0) return [0, 0, 0];
  return [(x * luminance) / y, luminance, ((1 - x - y) * luminance) / y];
}

const gamma = (c: number) => (c <= 0.0031308 ? 12.92 * c : 1.055 * Math.pow(c, 1 / 2.4) - 0.055);

/** XYZ → sRGB (D65), normalizado para que el canal más alto quede en 1. */
export function xyzToSrgb([X, Y, Z]: [number, number, number]): [number, number, number] {
  let r = 3.2404542 * X - 1.5371385 * Y - 0.4985314 * Z;
  let g = -0.969266 * X + 1.8760108 * Y + 0.041556 * Z;
  let b = 0.0556434 * X - 0.2040259 * Y + 1.0572252 * Z;
  // Orden obligatorio: recortar negativos (fuera del gamut sRGB), normalizar en luz LINEAL
  // y recién después aplicar gamma. Normalizar después de la gamma es el error clásico.
  r = Math.max(0, r);
  g = Math.max(0, g);
  b = Math.max(0, b);
  const max = Math.max(r, g, b, 1e-9);
  return [gamma(r / max), gamma(g / max), gamma(b / max)];
}

/** CCT → HSV con V=1 (el brillo se maneja aparte). Usa el locus de luz de día si `sky`. */
export function cctToHsv(cct: number, sky = false): Hsv {
  const xy = sky && cct >= 4000 ? daylightXy(cct) : planckianXy(cct);
  const [r, g, b] = xyzToSrgb(xyToXyz(xy));
  const hsv = rgbToHsv(r * 255, g * 255, b * 255);
  return { ...hsv, v: 1 };
}

export function cctToRgb255(cct: number, sky = false): [number, number, number] {
  const xy = sky && cct >= 4000 ? daylightXy(cct) : planckianXy(cct);
  return xyzToSrgb(xyToXyz(xy)).map((c) => Math.round(c * 255)) as [number, number, number];
}
