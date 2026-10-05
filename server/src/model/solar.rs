//! Posición solar — algoritmo NOAA (Solar Calculator), precisión ~0.01° para años 1900-2100.
//! Todo se calcula en UTC a partir de un timestamp (ms); la zona horaria sólo importa para mostrar.
//! Referencia: NOAA Global Monitoring Laboratory, Solar Calculation Details.

use serde::Serialize;

const RAD: f64 = std::f64::consts::PI / 180.0;
const DEG: f64 = 180.0 / std::f64::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SolarPosition {
    /// Elevación aparente en grados (geométrica + refracción atmosférica).
    pub elevation: f64,
    /// Elevación geométrica, sin refracción: la que usan los umbrales de orto/ocaso y crepúsculos.
    pub elevation_geometric: f64,
    /// Azimut en grados desde el norte, sentido horario (0 N, 90 E, 180 S, 270 O).
    pub azimuth: f64,
    /// Declinación solar en grados.
    pub declination: f64,
    /// Ecuación del tiempo en minutos.
    pub equation_of_time: f64,
}

fn julian_day(ms: f64) -> f64 {
    ms / 86_400_000.0 + 2440587.5
}

fn julian_century(jd: f64) -> f64 {
    (jd - 2451545.0) / 36525.0
}

/// Refracción atmosférica aproximada (NOAA), en grados, para una elevación geométrica.
fn refraction(elevation: f64) -> f64 {
    if elevation > 85.0 {
        return 0.0;
    }
    let te = (elevation * RAD).tan();
    let r = if elevation > 5.0 {
        58.1 / te - 0.07 / te.powi(3) + 0.000086 / te.powi(5)
    } else if elevation > -0.575 {
        1735.0 + elevation * (-518.2 + elevation * (103.4 + elevation * (-12.79 + elevation * 0.711)))
    } else {
        -20.772 / te
    };
    r / 3600.0
}

struct SolarBase {
    declination: f64,
    equation_of_time: f64,
}

fn solar_base(t: f64) -> SolarBase {
    let l0 = (280.46646 + t * (36000.76983 + t * 0.0003032)) % 360.0;
    let m = 357.52911 + t * (35999.05029 - 0.0001537 * t);
    let e = 0.016708634 - t * (0.000042037 + 0.0000001267 * t);
    let c = (m * RAD).sin() * (1.914602 - t * (0.004817 + 0.000014 * t))
        + (2.0 * m * RAD).sin() * (0.019993 - 0.000101 * t)
        + (3.0 * m * RAD).sin() * 0.000289;
    let true_long = l0 + c;
    let omega = 125.04 - 1934.136 * t;
    let apparent_longitude = true_long - 0.00569 - 0.00478 * (omega * RAD).sin();
    let seconds = 21.448 - t * (46.815 + t * (0.00059 - t * 0.001813));
    let e0 = 23.0 + (26.0 + seconds / 60.0) / 60.0;
    let obliquity = e0 + 0.00256 * (omega * RAD).cos();
    let declination = ((obliquity * RAD).sin() * (apparent_longitude * RAD).sin()).asin() * DEG;

    let y = ((obliquity / 2.0) * RAD).tan().powi(2);
    let eq_time = 4.0
        * DEG
        * (y * (2.0 * l0 * RAD).sin() - 2.0 * e * (m * RAD).sin() + 4.0 * e * y * (m * RAD).sin() * (2.0 * l0 * RAD).cos()
            - 0.5 * y * y * (4.0 * l0 * RAD).sin()
            - 1.25 * e * e * (2.0 * m * RAD).sin());

    SolarBase { declination, equation_of_time: eq_time }
}

pub fn solar_position(ms: f64, lat: f64, lon: f64) -> SolarPosition {
    let t = julian_century(julian_day(ms));
    let SolarBase { declination, equation_of_time } = solar_base(t);

    let minutes_utc = (ms / 60_000.0) % 1440.0;
    let true_solar_time = (minutes_utc + equation_of_time + 4.0 * lon + 1440.0) % 1440.0;
    let hour_angle = true_solar_time / 4.0 - 180.0;

    let lat_r = lat * RAD;
    let dec_r = declination * RAD;
    let ha_r = hour_angle * RAD;
    let cos_zenith = lat_r.sin() * dec_r.sin() + lat_r.cos() * dec_r.cos() * ha_r.cos();
    let zenith = cos_zenith.clamp(-1.0, 1.0).acos() * DEG;
    let elevation_geom = 90.0 - zenith;

    // Convención NOAA: el arco-coseno se mide desde el sur y se rota 180° para
    // referirlo al norte (por eso el +180 / 540-A según el lado del meridiano).
    let denom = lat_r.cos() * (zenith * RAD).sin();
    let azimuth = if denom.abs() > 1e-9 {
        let cos_az = (lat_r.sin() * (zenith * RAD).cos() - dec_r.sin()) / denom;
        let a = cos_az.clamp(-1.0, 1.0).acos() * DEG;
        if hour_angle > 0.0 { (a + 180.0) % 360.0 } else { (540.0 - a) % 360.0 }
    } else if lat > 0.0 {
        180.0
    } else {
        0.0
    };

    SolarPosition {
        elevation: elevation_geom + refraction(elevation_geom),
        elevation_geometric: elevation_geom,
        azimuth,
        declination,
        equation_of_time,
    }
}

/// Hora UTC (ms) del cruce de una elevación dada; `None` si no ocurre ese día (sol de medianoche / noche polar).
fn crossing_time(day_start_utc: f64, lat: f64, lon: f64, target_elevation: f64, morning: bool) -> Option<f64> {
    // Bisección sobre la elevación GEOMÉTRICA: los umbrales estándar (-0.833° para el orto/ocaso,
    // -6/-12/-18° para los crepúsculos) ya llevan la refracción incorporada; aplicarla otra vez
    // alargaría el día unos 2 minutos.
    let el = |ms: f64| solar_position(ms, lat, lon).elevation_geometric - target_elevation;
    let noon = solar_noon(day_start_utc, lon);
    let (a, b) = if morning { (noon - 12.0 * 3_600_000.0, noon) } else { (noon, noon + 12.0 * 3_600_000.0) };
    let mut fa = el(a);
    let fb = el(b);
    if fa == 0.0 {
        return Some(a);
    }
    if fb == 0.0 {
        return Some(b);
    }
    if (fa > 0.0) == (fb > 0.0) {
        return None;
    }
    let (mut lo, mut hi) = (a, b);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        let fm = el(mid);
        if (fm > 0.0) == (fa > 0.0) {
            lo = mid;
            fa = fm;
        } else {
            hi = mid;
        }
    }
    Some((lo + hi) / 2.0)
}

/// Mediodía solar (ms UTC) del día que contiene `ref_ms`.
pub fn solar_noon(ref_ms: f64, lon: f64) -> f64 {
    let day = (ref_ms / 86_400_000.0).floor() * 86_400_000.0;
    let t = julian_century(julian_day(day + 43_200_000.0));
    let SolarBase { equation_of_time, .. } = solar_base(t);
    day + (720.0 - 4.0 * lon - equation_of_time) * 60_000.0
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SunTimes {
    pub solar_noon: f64,
    pub sunrise: Option<f64>,
    pub sunset: Option<f64>,
    /// Fin del crepúsculo civil por la mañana / comienzo por la tarde (-6°).
    pub civil_dawn: Option<f64>,
    pub civil_dusk: Option<f64>,
    /// Crepúsculo náutico (-12°) y astronómico (-18°).
    pub nautical_dawn: Option<f64>,
    pub nautical_dusk: Option<f64>,
    pub astronomical_dawn: Option<f64>,
    pub astronomical_dusk: Option<f64>,
    /// Hora dorada: el sol cruza los 6°.
    pub golden_morning: Option<f64>,
    pub golden_evening: Option<f64>,
}

/// Orto/ocaso: centro del disco a -0.833° geométricos (34' de refracción estándar + 16' de radio solar).
pub const SUNRISE_ELEVATION: f64 = -0.833;

pub fn sun_times(ref_ms: f64, lat: f64, lon: f64) -> SunTimes {
    let at = |elev: f64, morning: bool| crossing_time(ref_ms, lat, lon, elev, morning);
    SunTimes {
        solar_noon: solar_noon(ref_ms, lon),
        sunrise: at(SUNRISE_ELEVATION, true),
        sunset: at(SUNRISE_ELEVATION, false),
        civil_dawn: at(-6.0, true),
        civil_dusk: at(-6.0, false),
        nautical_dawn: at(-12.0, true),
        nautical_dusk: at(-12.0, false),
        astronomical_dawn: at(-18.0, true),
        astronomical_dusk: at(-18.0, false),
        golden_morning: at(6.0, true),
        golden_evening: at(6.0, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{close_to, iso_ms};

    const BA: (f64, f64) = (-34.65, -59.43); // Buenos Aires (provincia)

    #[test]
    fn la_declinacion_llega_a_23_44_en_los_solsticios_y_0_en_los_equinoccios() {
        let dec = |iso: &str| solar_position(iso_ms(iso), 0.0, 0.0).declination;
        assert!(close_to(dec("2026-06-21T12:00:00Z"), 23.44, 1.0));
        assert!(close_to(dec("2026-12-21T12:00:00Z"), -23.44, 1.0));
        assert!(dec("2026-03-20T12:00:00Z").abs() < 0.5);
        assert!(dec("2026-09-23T12:00:00Z").abs() < 0.5);
    }

    // Extremos conocidos: ~-14.2 min a mediados de febrero, ~+16.4 min a principios de noviembre.
    #[test]
    fn la_ecuacion_del_tiempo_reproduce_los_extremos_anuales() {
        let eot = |iso: &str| solar_position(iso_ms(iso), 0.0, 0.0).equation_of_time;
        assert!(close_to(eot("2026-02-11T12:00:00Z"), -14.2, 0.0));
        assert!(close_to(eot("2026-11-03T12:00:00Z"), 16.4, 0.0));
        assert!(close_to(eot("2026-05-14T12:00:00Z"), 3.7, 0.0));
        assert!(close_to(eot("2026-07-26T12:00:00Z"), -6.5, 0.0));
    }

    #[test]
    fn el_mediodia_en_greenwich_cae_cerca_de_las_12_utc() {
        let ms = solar_noon(iso_ms("2026-04-15T00:00:00Z"), 0.0);
        let eot = solar_position(ms, 0.0, 0.0).equation_of_time;
        let minutes_utc = (ms % 86_400_000.0) / 60_000.0;
        assert!(close_to(minutes_utc, 720.0 - eot, 0.0));
    }

    #[test]
    fn la_elevacion_maxima_coincide_con_90_menos_lat_menos_declinacion() {
        let noon = solar_noon(iso_ms("2026-01-15T00:00:00Z"), BA.1);
        let pos = solar_position(noon, BA.0, BA.1);
        let expected = 90.0 - (BA.0 - pos.declination).abs();
        assert!(close_to(pos.elevation, expected, 0.0));
    }

    #[test]
    fn la_elevacion_en_los_cruces_es_menos_0_833_y_la_aparente_cerca_de_0() {
        let t = sun_times(iso_ms("2026-08-25T12:00:00Z"), BA.0, BA.1);
        for ms in [t.sunrise, t.sunset] {
            let pos = solar_position(ms.expect("hay orto y ocaso"), BA.0, BA.1);
            assert!(close_to(pos.elevation_geometric, -0.833, 1.0));
            // Visto desde la Tierra el disco aparece justo sobre el horizonte.
            assert!(pos.elevation.abs() < 0.5);
        }
    }

    #[test]
    fn los_crepusculos_quedan_ordenados_y_con_las_elevaciones_correctas() {
        let t = sun_times(iso_ms("2026-08-25T12:00:00Z"), BA.0, BA.1);
        let el = |ms: Option<f64>| solar_position(ms.unwrap(), BA.0, BA.1).elevation_geometric;
        assert!(close_to(el(t.civil_dawn), -6.0, 1.0));
        assert!(close_to(el(t.nautical_dawn), -12.0, 1.0));
        assert!(close_to(el(t.astronomical_dawn), -18.0, 1.0));
        assert!(close_to(el(t.golden_morning), 6.0, 1.0));
        let u = |x: Option<f64>| x.unwrap();
        assert!(u(t.astronomical_dawn) < u(t.nautical_dawn));
        assert!(u(t.nautical_dawn) < u(t.civil_dawn));
        assert!(u(t.civil_dawn) < u(t.sunrise));
        assert!(u(t.sunrise) < u(t.golden_morning));
        assert!(u(t.golden_morning) < t.solar_noon);
        assert!(t.solar_noon < u(t.golden_evening));
        assert!(u(t.sunset) < u(t.civil_dusk));
        assert!(u(t.civil_dusk) < u(t.astronomical_dusk));
    }

    #[test]
    fn en_verano_austral_el_dia_es_mas_largo_que_en_invierno() {
        let len = |iso: &str| {
            let t = sun_times(iso_ms(iso), BA.0, BA.1);
            (t.sunset.unwrap() - t.sunrise.unwrap()) / 3_600_000.0
        };
        let verano = len("2026-12-21T12:00:00Z");
        let invierno = len("2026-06-21T12:00:00Z");
        assert!(verano > 14.0);
        assert!(invierno < 10.0);
    }

    #[test]
    fn maneja_la_noche_polar_y_el_sol_de_medianoche() {
        let polar = sun_times(iso_ms("2026-12-21T12:00:00Z"), 78.9, 11.9); // Svalbard, noche polar
        assert_eq!(polar.sunrise, None);
        assert_eq!(polar.sunset, None);
        let verano = sun_times(iso_ms("2026-06-21T12:00:00Z"), 78.9, 11.9); // sol de medianoche
        assert_eq!(verano.sunrise, None);
        assert!(solar_position(iso_ms("2026-06-21T00:00:00Z"), 78.9, 11.9).elevation > 0.0);
    }

    #[test]
    fn a_mediodia_el_sol_esta_al_norte_en_el_sur_y_al_sur_en_el_norte() {
        let noon_ba = solar_noon(iso_ms("2026-06-21T00:00:00Z"), BA.1);
        assert!(close_to(solar_position(noon_ba, BA.0, BA.1).azimuth, 0.0, 0.0));
        let noon_madrid = solar_noon(iso_ms("2026-06-21T00:00:00Z"), -3.7);
        assert!(close_to(solar_position(noon_madrid, 40.4, -3.7).azimuth, 180.0, 0.0));
    }

    #[test]
    fn en_verano_boreal_sale_por_el_noreste_y_se_pone_por_el_noroeste() {
        let t = sun_times(iso_ms("2026-06-21T12:00:00Z"), 40.4, -3.7);
        let salida = solar_position(t.sunrise.unwrap(), 40.4, -3.7).azimuth;
        let puesta = solar_position(t.sunset.unwrap(), 40.4, -3.7).azimuth;
        assert!(salida > 45.0 && salida < 90.0);
        assert!(puesta > 270.0 && puesta < 315.0);
        assert!(close_to(salida + puesta, 360.0, 0.0));
    }

    // Valores publicados por Open-Meteo en UTC para -34.65/-59.43. La referencia viene
    // redondeada al minuto, así que el desfase absoluto tolerado es 2 min.
    const CASOS: [(&str, &str, &str); 3] = [
        ("2026-08-25", "2026-08-25T10:25:00Z", "2026-08-25T21:34:00Z"),
        ("2026-08-26", "2026-08-26T10:23:00Z", "2026-08-26T21:34:00Z"),
        ("2026-08-27", "2026-08-27T10:22:00Z", "2026-08-27T21:35:00Z"),
    ];

    #[test]
    fn coincide_con_open_meteo_dentro_de_2_minutos() {
        for (dia, sunrise, sunset) in CASOS {
            let t = sun_times(iso_ms(&format!("{dia}T12:00:00Z")), BA.0, BA.1);
            assert!((t.sunrise.unwrap() - iso_ms(sunrise)).abs() / 60_000.0 < 2.0, "{dia}");
            assert!((t.sunset.unwrap() - iso_ms(sunset)).abs() / 60_000.0 < 2.0, "{dia}");
        }
    }

    // Chequeo más estricto y sin sesgo de redondeo: el LARGO del día. Detecta que la
    // refracción no se aplique dos veces (ese bug alargaba el día ~2.4 min).
    #[test]
    fn tiene_el_mismo_largo_de_dia_que_open_meteo() {
        for (dia, sunrise, sunset) in CASOS {
            let t = sun_times(iso_ms(&format!("{dia}T12:00:00Z")), BA.0, BA.1);
            let mio = (t.sunset.unwrap() - t.sunrise.unwrap()) / 1000.0;
            let referencia = (iso_ms(sunset) - iso_ms(sunrise)) / 1000.0;
            assert!((mio - referencia).abs() < 40.0, "{dia}");
        }
    }
}
