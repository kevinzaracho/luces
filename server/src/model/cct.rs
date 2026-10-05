//! Temperatura de color correlacionada (CCT) → color.
//!
//! Se usa para los tonos que la lámpara no puede dar en modo blanco: su canal blanco
//! llega hasta 2700 K, pero un amanecer real anda por 1800-2200 K, así que ese tramo
//! se reproduce en modo color mezclando RGB.
//!
//! Locus de Planck: aproximación cúbica de Kim et al. (1667–25000 K).
//! Locus de luz de día (serie D de la CIE): para el cielo, válido de 4000 a 25000 K.

use super::colour::{Hsv, rgb_to_hsv};
use crate::js;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Xy {
    pub x: f64,
    pub y: f64,
}

/// Cromaticidad del cuerpo negro a temperatura T (K). Kim et al., 1667–25000 K.
pub fn planckian_xy(cct: f64) -> Xy {
    let t = cct.clamp(1667.0, 25000.0);
    let t2 = t * t;
    let t3 = t2 * t;
    let x = if t <= 4000.0 {
        -0.2661239e9 / t3 - 0.2343589e6 / t2 + 0.8776956e3 / t + 0.17991
    } else {
        -3.0258469e9 / t3 + 2.1070379e6 / t2 + 0.2226347e3 / t + 0.24039
    };
    let x2 = x * x;
    let x3 = x2 * x;
    let y = if t <= 2222.0 {
        -1.1063814 * x3 - 1.3481102 * x2 + 2.18555832 * x - 0.20219683
    } else if t <= 4000.0 {
        -0.9549476 * x3 - 1.37418593 * x2 + 2.09137015 * x - 0.16748867
    } else {
        3.081758 * x3 - 5.8733867 * x2 + 3.75112997 * x - 0.37001483
    };
    Xy { x, y }
}

/// Cromaticidad de la luz de día CIE (serie D). Válida 4000–25000 K: es el color del cielo, más verde-azul que un cuerpo negro.
pub fn daylight_xy(cct: f64) -> Xy {
    let t = cct.clamp(4000.0, 25000.0);
    let t2 = t * t;
    let t3 = t2 * t;
    let x = if t <= 7000.0 {
        0.244063 + 0.09911e3 / t + 2.9678e6 / t2 - 4.607e9 / t3
    } else {
        0.23704 + 0.24748e3 / t + 1.9018e6 / t2 - 2.0064e9 / t3
    };
    let y = -3.0 * x * x + 2.87 * x - 0.275;
    Xy { x, y }
}

/// xyY → XYZ (Y = luminancia relativa).
pub fn xy_to_xyz(Xy { x, y }: Xy, luminance: f64) -> [f64; 3] {
    if y <= 0.0 {
        return [0.0, 0.0, 0.0];
    }
    [(x * luminance) / y, luminance, ((1.0 - x - y) * luminance) / y]
}

fn gamma(c: f64) -> f64 {
    if c <= 0.0031308 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// XYZ → sRGB (D65), normalizado para que el canal más alto quede en 1.
pub fn xyz_to_srgb([x, y, z]: [f64; 3]) -> [f64; 3] {
    let r = 3.2404542 * x - 1.5371385 * y - 0.4985314 * z;
    let g = -0.969266 * x + 1.8760108 * y + 0.041556 * z;
    let b = 0.0556434 * x - 0.2040259 * y + 1.0572252 * z;
    // Orden obligatorio: recortar negativos (fuera del gamut sRGB), normalizar en luz LINEAL
    // y recién después aplicar gamma. Normalizar después de la gamma es el error clásico.
    let (r, g, b) = (r.max(0.0), g.max(0.0), b.max(0.0));
    let max = r.max(g).max(b).max(1e-9);
    [gamma(r / max), gamma(g / max), gamma(b / max)]
}

fn locus(cct: f64, sky: bool) -> Xy {
    if sky && cct >= 4000.0 { daylight_xy(cct) } else { planckian_xy(cct) }
}

/// CCT → HSV con V=1 (el brillo se maneja aparte). Usa el locus de luz de día si `sky`.
pub fn cct_to_hsv(cct: f64, sky: bool) -> Hsv {
    let [r, g, b] = xyz_to_srgb(xy_to_xyz(locus(cct, sky), 1.0));
    Hsv { v: 1.0, ..rgb_to_hsv(r * 255.0, g * 255.0, b * 255.0) }
}

pub fn cct_to_rgb255(cct: f64, sky: bool) -> [f64; 3] {
    xyz_to_srgb(xy_to_xyz(locus(cct, sky), 1.0)).map(|c| js::round(c * 255.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::close_to;

    #[test]
    fn locus_de_planck_kim_et_al() {
        // Valores de referencia CIE para el cuerpo negro.
        let referencia = [
            (2000.0, 0.5267, 0.4133),
            (2856.0, 0.4476, 0.4074), // iluminante A
            (4000.0, 0.3805, 0.3768),
            (6500.0, 0.3135, 0.3237),
            (10000.0, 0.2807, 0.2884),
        ];
        for (t, x, y) in referencia {
            let xy = planckian_xy(t);
            assert!(close_to(xy.x, x, 2.0), "{t} K: x={}", xy.x);
            assert!(close_to(xy.y, y, 2.0), "{t} K: y={}", xy.y);
        }
    }

    #[test]
    fn satura_fuera_del_rango_valido_en_vez_de_devolver_disparates() {
        assert_eq!(planckian_xy(500.0), planckian_xy(1667.0));
        assert_eq!(planckian_xy(99999.0), planckian_xy(25000.0));
    }

    // D65 ≈ (0.3127, 0.3290) y D50 ≈ (0.3457, 0.3585); la fórmula usa la escala de 1931,
    // por eso se evalúa en 6504 y 5003 K.
    #[test]
    fn locus_de_luz_de_dia_reproduce_d65_y_d50() {
        let d65 = daylight_xy(6504.0);
        assert!(close_to(d65.x, 0.3127, 2.0));
        assert!(close_to(d65.y, 0.329, 2.0));
        let d50 = daylight_xy(5003.0);
        assert!(close_to(d50.x, 0.3457, 2.0));
        assert!(close_to(d50.y, 0.3585, 2.0));
    }

    #[test]
    fn el_cielo_es_mas_azul_que_el_cuerpo_negro_a_la_misma_temperatura() {
        for t in [5000.0, 6500.0, 9000.0] {
            assert!(daylight_xy(t).x < planckian_xy(t).x + 0.01);
        }
    }

    #[test]
    fn las_temperaturas_bajas_son_anaranjadas_y_las_altas_azuladas() {
        let [r1, g1, b1] = cct_to_rgb255(1800.0, false);
        assert_eq!(r1, 255.0);
        assert!(b1 < 60.0);
        assert!(g1 > 60.0 && g1 < 160.0);
        let [r2, g2, b2] = cct_to_rgb255(10000.0, false);
        assert_eq!(b2, 255.0);
        assert!(r2 < 230.0);
        assert!(g2 > 200.0);
    }

    #[test]
    fn cerca_de_6500_k_queda_casi_blanco() {
        let c = cct_to_rgb255(6500.0, false);
        let max = c.iter().cloned().fold(f64::MIN, f64::max);
        let min = c.iter().cloned().fold(f64::MAX, f64::min);
        assert!(max - min < 45.0);
    }

    // En el tramo cálido el locus mantiene el tono naranja y lo que cambia es la
    // saturación: a 1700 K es naranja puro y a 4000 K es un naranja muy lavado.
    #[test]
    fn mantiene_el_tono_en_la_banda_naranja_en_todo_el_tramo_calido() {
        for t in (1700..=4000).step_by(50) {
            let h = cct_to_hsv(f64::from(t), false).h;
            assert!(h > 25.0 && h < 35.0, "{t} K: h={h}");
        }
    }

    #[test]
    fn no_tiene_saltos_de_color_al_cruzar_el_borde_del_gamut() {
        let mut prev = cct_to_rgb255(1667.0, false);
        for t in (1700..=6500).step_by(50) {
            let cur = cct_to_rgb255(f64::from(t), false);
            let salto = (0..3).map(|i| (cur[i] - prev[i]).abs()).fold(0.0, f64::max);
            // El azul salta de 0 a 12/255 justo en el borde del gamut porque la curva gamma
            // de sRGB es muy empinada cerca de cero. Es imperceptible en un naranja saturado.
            assert!(salto <= 12.0, "{t} K: salto de {salto}");
            prev = cur;
        }
    }

    // La lámpara recibe HSV, así que la continuidad que importa es ésta. El tono sólo se usa
    // por debajo de 2700 K (arriba va el canal blanco): cerca del blanco neutro (~6200 K) el
    // tono es numéricamente inestable y da la vuelta por 360°, pero con saturación ~0.02 no se ve.
    #[test]
    fn el_tono_y_la_saturacion_varian_de_forma_continua_en_el_tramo_de_color() {
        let mut prev = cct_to_hsv(1667.0, false);
        for t in (1700..=2800).step_by(25) {
            let cur = cct_to_hsv(f64::from(t), false);
            assert!((cur.h - prev.h).abs() < 2.0);
            assert!((cur.s - prev.s).abs() < 0.06);
            prev = cur;
        }
    }

    #[test]
    fn cerca_del_blanco_neutro_la_saturacion_es_despreciable() {
        for t in (6000..=6400).step_by(50) {
            assert!(cct_to_hsv(f64::from(t), false).s < 0.06);
        }
    }

    #[test]
    fn la_saturacion_baja_de_forma_monotona_con_la_temperatura() {
        let mut prev = cct_to_hsv(1900.0, false).s;
        for t in (1950..=6500).step_by(50) {
            let s = cct_to_hsv(f64::from(t), false).s;
            assert!(s <= prev + 1e-9);
            prev = s;
        }
        assert!(cct_to_hsv(1900.0, false).s > 0.9);
        assert!(cct_to_hsv(4000.0, false).s < 0.45);
    }

    #[test]
    fn devuelve_v_1_siempre() {
        for t in [1700.0, 3000.0, 6500.0, 12000.0] {
            assert_eq!(cct_to_hsv(t, false).v, 1.0);
        }
    }
}
