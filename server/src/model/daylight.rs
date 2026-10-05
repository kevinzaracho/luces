//! Modelo de luz natural: de la posición del sol + nubosidad a "cómo se ve la luz afuera".
//!
//! Iluminancia: modelo ATMOS de Janiczek & DeYoung (1987), USNO Circular 171. Una sola
//! expresión continua de +90° a -18° que además separa el haz directo de la luz difusa
//! del cielo, que es justo lo que hace falta para mezclar la temperatura de color.
//!
//! Temperatura de color: el haz directo se enrojece al bajar el sol (Rayleigh), pero la luz
//! GLOBAL (sol + cielo) se vuelve más AZUL, porque cerca del horizonte casi toda la luz que
//! llega es cielo difuso (Peyvandi et al., JOSA A 33(6):1049, 2016). Un ambiente con ventana
//! queda en el medio: se mezcla con el peso `direct_weight`.
//!
//! Nubes: atenúan la iluminancia según Kasten & Czeplak (1980) y llevan la temperatura de
//! color a ~6500 K de forma casi independiente de la altura del sol (Lee & Hernández-Andrés,
//! Appl. Opt. 44(27):5712, 2005).
//!
//! Todas las interpolaciones de temperatura de color se hacen en MIRED (10^6/K), que es la
//! escala perceptualmente uniforme; interpolar en kelvin deforma los tonos cálidos.

use super::cct::cct_to_hsv;
use super::colour::Hsv;
use crate::js;
use serde::{Deserialize, Serialize};

const RAD: f64 = std::f64::consts::PI / 180.0;

/// Luz de estrellas y luminiscencia atmosférica: piso absoluto de iluminancia.
pub const STARLIGHT_LUX: f64 = 0.0005;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Illuminance {
    pub total: f64,
    pub direct: f64,
    pub diffuse: f64,
    /// Haz solar con incidencia normal (sin proyectar sobre ninguna superficie).
    pub beam_normal: f64,
}

/// Radio aparente del disco solar. Entre -0.27° y +0.27° el sol está saliendo: el haz aparece de a poco.
pub const SUN_DISC_RADIUS: f64 = 0.27;

/// Fracción del disco solar por encima del horizonte, 0 a 1. Evita que el haz se prenda de golpe.
pub fn sun_disc_fraction(elevation_deg: f64) -> f64 {
    ((elevation_deg + SUN_DISC_RADIUS) / (2.0 * SUN_DISC_RADIUS)).clamp(0.0, 1.0)
}

/// Iluminancia horizontal con cielo despejado, en lux, separada en haz directo y difusa.
/// Válida desde el cenit hasta el crepúsculo astronómico.
pub fn clear_sky_illuminance(elevation_deg: f64) -> Illuminance {
    let x = 753.66156; // radio terrestre / altura de escala
    let h = elevation_deg * RAD;
    let u = h.sin();
    let s = ((x * h.cos()) / (x + 1.0)).asin();
    let air_mass = x * (s.cos() - u) + s.cos();
    let extinction = (-0.21 * air_mass).exp();
    let direct = extinction * u.max(0.0);
    let diffuse = 0.0289 * (-0.042 * air_mass).exp() * (1.0 + ((elevation_deg + 90.0) * u) / 57.29577951);
    let scale = 133775.0;
    Illuminance {
        direct: (direct * scale).max(0.0),
        diffuse: (diffuse * scale).max(0.0),
        total: ((direct + diffuse.max(0.0)) * scale).max(0.0),
        beam_normal: extinction * scale,
    }
}

type Anchor = (f64, f64);

/// Interpolación lineal sobre una tabla ordenada de mayor a menor elevación.
fn interpolate(table: &[Anchor], h: f64) -> f64 {
    if h >= table[0].0 {
        return table[0].1;
    }
    let last = table[table.len() - 1];
    if h <= last.0 {
        return last.1;
    }
    for i in 1..table.len() {
        let (h1, v1) = table[i];
        if h >= h1 {
            let (h0, v0) = table[i - 1];
            let t = (h - h1) / (h0 - h1);
            return v1 + (v0 - v1) * t;
        }
    }
    last.1
}

fn mired(kelvin: f64) -> f64 {
    1e6 / kelvin
}

fn kelvin(mired: f64) -> f64 {
    1e6 / mired
}

/// Temperatura de color del haz solar directo. Baja al acercarse al horizonte por dispersión
/// de Rayleigh: a 2° de altura ya está en ~2080 K (el naranja del amanecer).
const DIRECT_CCT: [Anchor; 13] = [
    (90.0, 5564.0),
    (60.0, 5479.0),
    (45.0, 5344.0),
    (30.0, 5069.0),
    (20.0, 4705.0),
    (15.0, 4400.0),
    (10.0, 3925.0),
    (5.0, 3075.0),
    (4.0, 2811.0),
    (3.0, 2489.0),
    (2.0, 2082.0),
    (1.0, 1548.0),
    (0.0, 1400.0),
];

/// Temperatura de color de la luz difusa del cielo despejado. Mínimo cerca de los 10° y
/// sube hacia el crepúsculo: es el azul de la hora azul.
const SKY_CCT: [Anchor; 18] = [
    (90.0, 12671.0),
    (60.0, 12122.0),
    (45.0, 11899.0),
    (30.0, 11526.0),
    (20.0, 11099.0),
    (15.0, 10908.0),
    (10.0, 10692.0),
    (5.0, 10799.0),
    (4.0, 10962.0),
    (3.0, 11129.0),
    (2.0, 11300.0),
    (1.0, 11592.0),
    (0.0, 11900.0),
    (-2.0, 12800.0),
    (-4.0, 13600.0),
    (-6.0, 14500.0),
    (-12.0, 15500.0),
    (-18.0, 16000.0),
];

pub fn direct_beam_cct(elevation_deg: f64) -> f64 {
    interpolate(&DIRECT_CCT, elevation_deg)
}

pub fn sky_diffuse_cct(elevation_deg: f64) -> f64 {
    interpolate(&SKY_CCT, elevation_deg)
}

/// Temperatura de color de la luz global (horizontal): mezcla del haz y del cielo pesada por
/// cuánta luz aporta cada uno. Cerca del horizonte el cielo domina, así que sube.
pub fn global_cct(elevation_deg: f64) -> f64 {
    let Illuminance { direct, diffuse, .. } = clear_sky_illuminance(elevation_deg);
    let total = direct + diffuse;
    if total <= 0.0 {
        return sky_diffuse_cct(elevation_deg);
    }
    let f_direct = direct / total;
    kelvin(f_direct * mired(direct_beam_cct(elevation_deg)) + (1.0 - f_direct) * mired(sky_diffuse_cct(elevation_deg)))
}

/// Temperatura de color que entra por una ventana VERTICAL orientada al sol.
///
/// Es la clave de por qué un atardecer se ve dorado adentro y no azul: una superficie
/// horizontal recibe el haz con incidencia rasante (∝ sen h) y por eso al ras del horizonte
/// casi toda su luz es cielo difuso; una ventana vertical lo recibe casi de frente (∝ cos h),
/// así que el haz —que a esa altura está bien rojo— sigue mandando. Cuando el sol se esconde
/// el haz vale 0 y esto converge solo a la luz del cielo.
pub fn window_cct(elevation_deg: f64) -> f64 {
    let Illuminance { diffuse, beam_normal, .. } = clear_sky_illuminance(elevation_deg);
    // El disco tarda ~0.54° en asomar entero: sin esa rampa el haz se encendería de golpe
    // y la lámpara pegaría un salto de color de varios miles de kelvin en segundos.
    let v_direct = beam_normal * (elevation_deg * RAD).cos() * sun_disc_fraction(elevation_deg);
    let v_diffuse = 0.5 * diffuse; // una pared ve la mitad de la bóveda celeste
    let total = v_direct + v_diffuse;
    if total <= 0.0 {
        return sky_diffuse_cct(elevation_deg);
    }
    let f = v_direct / total;
    kelvin(f * mired(direct_beam_cct(elevation_deg)) + (1.0 - f) * mired(sky_diffuse_cct(elevation_deg)))
}

/// Temperatura de color del cielo despejado tal como se percibe adentro.
/// `direct_weight` dice cuánto sol directo entra:
///   0   = ventana sin sol directo (luz global pura: los atardeceres se ponen azules)
///   0.5 = equilibrado, se lee como "hora dorada" sin irse al azul
///   1   = ventana de cara al sol
pub fn clear_sky_cct(elevation_deg: f64, direct_weight: f64) -> f64 {
    let w = direct_weight.clamp(0.0, 1.0);
    kelvin(w * mired(window_cct(elevation_deg)) + (1.0 - w) * mired(global_cct(elevation_deg)))
}

/// Cielo totalmente cubierto: ~6500 K, casi independiente de la altura del sol, más azul cerca del horizonte.
pub fn overcast_cct(elevation_deg: f64) -> f64 {
    6500.0 + 2800.0 * ((8.0 - elevation_deg) / 8.0).clamp(0.0, 1.0)
}

/// Atenuación por nubes (Kasten & Czeplak, 1980): G/G_despejado = 1 - 0.75·(N/8)^3.4.
/// La relación está medida sobre irradiancia; en lux atenúa ~7% menos porque la eficacia
/// luminosa sube con cielo cubierto, así que el piso con cielo tapado queda en 0.25·1.07.
/// Escrita como 1 - (1-piso)·c^3.4 para que valga exactamente 1 sin nubes y sea invertible.
const OVERCAST_FLOOR: f64 = 0.25 * 1.07;
const OVERCAST_FLOOR_HEAVY: f64 = 0.1 * 1.07; // estratos oscuros (divisor de la USNO Circular 171)

pub fn cloud_attenuation(cloud_fraction: f64, heavy: bool) -> f64 {
    let c = cloud_fraction.clamp(0.0, 1.0);
    let floor = if heavy { OVERCAST_FLOOR_HEAVY } else { OVERCAST_FLOOR };
    1.0 - (1.0 - floor) * c.powf(3.4)
}

/// Inversa de `cloud_attenuation`: de cuánta luz llega a qué fracción de nubes lo explica.
pub fn cloud_from_attenuation(attenuation: f64, heavy: bool) -> f64 {
    let floor = if heavy { OVERCAST_FLOOR_HEAVY } else { OVERCAST_FLOOR };
    let a = attenuation.clamp(floor, 1.0);
    ((1.0 - a) / (1.0 - floor)).powf(1.0 / 3.4).clamp(0.0, 1.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkyPhase {
    Noche,
    Astronomico,
    Nautico,
    Civil,
    Dorada,
    Dia,
}

pub fn sky_phase(elevation_deg: f64) -> SkyPhase {
    if elevation_deg > 6.0 {
        SkyPhase::Dia
    } else if elevation_deg > -0.833 {
        SkyPhase::Dorada
    } else if elevation_deg > -6.0 {
        SkyPhase::Civil
    } else if elevation_deg > -12.0 {
        SkyPhase::Nautico
    } else if elevation_deg > -18.0 {
        SkyPhase::Astronomico
    } else {
        SkyPhase::Noche
    }
}

pub fn phase_label(phase: SkyPhase) -> &'static str {
    match phase {
        SkyPhase::Dia => "Día",
        SkyPhase::Dorada => "Hora dorada",
        SkyPhase::Civil => "Crepúsculo",
        SkyPhase::Nautico => "Hora azul",
        SkyPhase::Astronomico => "Casi de noche",
        SkyPhase::Noche => "Noche",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkyLight {
    pub elevation: f64,
    pub cloud_cover: f64,
    /// Lux horizontales estimados afuera, con nubes.
    pub illuminance: f64,
    /// Lo mismo pero con cielo despejado, para comparar.
    pub clear_illuminance: f64,
    pub cct: f64,
    pub phase: SkyPhase,
}

/// Estado de la luz exterior para una altura solar y una nubosidad dadas.
pub fn sky_light(elevation_deg: f64, cloud_cover: f64, direct_weight: f64, heavy_clouds: bool) -> SkyLight {
    let c = cloud_cover.clamp(0.0, 1.0);
    let clear = clear_sky_illuminance(elevation_deg);
    let clear_total = clear.total + STARLIGHT_LUX;
    let illuminance = clear.total * cloud_attenuation(c, heavy_clouds) + STARLIGHT_LUX;

    // La nubosidad tapa el sol de golpe, no de a poco: hasta que no está casi cubierto,
    // el disco solar sigue mandando el color. Por eso el peso va al cuadrado.
    let w = c * c;
    let m = (1.0 - w) * mired(clear_sky_cct(elevation_deg, direct_weight)) + w * mired(overcast_cct(elevation_deg));
    let cct = kelvin(m).min(10000.0);

    SkyLight { elevation: elevation_deg, cloud_cover: c, illuminance, clear_illuminance: clear_total, cct, phase: sky_phase(elevation_deg) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrightnessMapping {
    pub min_pct: f64,
    pub max_pct: f64,
    pub lux_min: f64,
    pub lux_max: f64,
}

pub const DEFAULT_BRIGHTNESS: BrightnessMapping = BrightnessMapping { min_pct: 2.0, max_pct: 100.0, lux_min: 10.0, lux_max: 10_000.0 };

/// Lux de afuera → brillo de la lámpara. Logarítmico (Weber-Fechner): el ojo se re-adapta a
/// lo largo de las seis décadas que hay entre la noche y el mediodía, así que el logaritmo
/// es la escala pareja, no una raíz cúbica. Sólo interesan las ~3 décadas centrales: una
/// lámpara no puede competir con 100.000 lux.
pub fn brightness_from_illuminance(lux: f64, map: BrightnessMapping) -> f64 {
    let BrightnessMapping { min_pct, max_pct, lux_min, lux_max } = map;
    let l = lux.max(1e-6);
    let t = (l.log10() - lux_min.log10()) / (lux_max.log10() - lux_min.log10());
    min_pct + (max_pct - min_pct) * t.clamp(0.0, 1.0)
}

// ---------------------------------------------------------------------------
// De la luz de afuera a lo que tiene que hacer la lámpara
// ---------------------------------------------------------------------------

/// Rango del canal blanco. Es el dato menos confiable de todo el modelo: el DP de temperatura
/// es un 0-1000 abstracto y cada fabricante lo mapea a los kelvin que quiere. La publicación de
/// estos focos dice 3000-6500 K, pero los genéricos de esta clase suelen ser 2700-6500 K.
/// Sin un colorímetro no hay forma de saberlo, así que es configurable: sólo cambia el número
/// que se muestra y dónde cae el corte hacia el modo color, no la luz que sale.
pub const WHITE_MIN_K: f64 = 2700.0;
pub const WHITE_MAX_K: f64 = 6500.0;

/// El modo color de estos focos usa sólo los LEDs de color: da bastante menos luz que el
/// canal blanco y, con saturación o brillo bajos, el PWM de los canales rojo y verde se corta
/// antes que el del azul y el resultado vira a violeta. Sólo se usa modo color cuando el color
/// es lo bastante saturado y hay brillo suficiente como para que valga la pena.
pub const COLOUR_MIN_SATURATION: f64 = 0.35;
pub const COLOUR_MIN_BRIGHTNESS: f64 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NightBehaviour {
    Apagar,
    Calido,
    Fiel,
}

/// Qué significa "seguir al exterior" para el brillo:
///  ambiente = el color sigue al cielo, pero el brillo se queda en un rango usable
///  fiel     = el brillo también sigue a la luz de afuera (bonito, pero de noche casi no ilumina)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrightnessProfile {
    pub min_brightness: f64,
    pub night_brightness: f64,
    pub lux_min: f64,
    pub lux_max: f64,
    pub night_lux: f64,
}

// El night_lux más alto de "ambiente" adelanta el pase a luz cálida para que el rato de
// luz fría de la hora azul no caiga justo cuando uno está usando el cuarto.
pub const BRIGHTNESS_AMBIENTE: BrightnessProfile =
    BrightnessProfile { min_brightness: 45.0, night_brightness: 60.0, lux_min: 30.0, lux_max: 8000.0, night_lux: 15.0 };
pub const BRIGHTNESS_FIEL: BrightnessProfile =
    BrightnessProfile { min_brightness: 2.0, night_brightness: 4.0, lux_min: 10.0, lux_max: 10_000.0, night_lux: 3.0 };

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaylightConfig {
    /// Sube cuando cambian los valores por defecto de forma que conviene re-aplicar.
    pub version: f64,
    pub latitude: f64,
    pub longitude: f64,
    pub place_name: String,
    pub timezone: String,
    /// Cuánto sol directo entra: 0 sin sol directo, 0.5 equilibrado, 1 ventana de cara al sol.
    pub direct_weight: f64,
    pub use_clouds: bool,
    pub heavy_clouds: bool,
    /// Permitir modo color para amaneceres (<2700 K) y horas azules (>6500 K).
    pub extended_colour: bool,
    pub min_brightness: f64,
    pub max_brightness: f64,
    pub lux_min: f64,
    pub lux_max: f64,
    pub night_behaviour: NightBehaviour,
    pub night_cct: f64,
    pub night_brightness: f64,
    /// Iluminancia exterior por debajo de la cual se considera de noche (lux).
    pub night_lux: f64,
    /// Kelvin reales que corresponden al extremo cálido y frío del canal blanco.
    pub white_min_k: f64,
    pub white_max_k: f64,
    pub interval_sec: f64,
    pub transition_ms: f64,
}

pub const DAYLIGHT_CONFIG_VERSION: f64 = 2.0;

pub fn default_daylight() -> DaylightConfig {
    let p = BRIGHTNESS_AMBIENTE;
    DaylightConfig {
        version: DAYLIGHT_CONFIG_VERSION,
        latitude: -34.65,
        longitude: -59.43,
        place_name: "Mercedes, Buenos Aires".into(),
        timezone: "America/Argentina/Buenos_Aires".into(),
        direct_weight: 0.5,
        use_clouds: true,
        heavy_clouds: false,
        extended_colour: false,
        min_brightness: p.min_brightness,
        max_brightness: 100.0,
        lux_min: p.lux_min,
        lux_max: p.lux_max,
        night_behaviour: NightBehaviour::Calido,
        night_cct: 2700.0,
        night_brightness: p.night_brightness,
        night_lux: p.night_lux,
        white_min_k: WHITE_MIN_K,
        white_max_k: WHITE_MAX_K,
        interval_sec: 45.0,
        transition_ms: 20_000.0,
    }
}

impl DaylightConfig {
    /// Aplica un perfil de brillo (lo que en TS era `{ ...cfg, ...BRIGHTNESS_PROFILES.x }`).
    pub fn with_profile(mut self, p: BrightnessProfile) -> Self {
        self.min_brightness = p.min_brightness;
        self.night_brightness = p.night_brightness;
        self.lux_min = p.lux_min;
        self.lux_max = p.lux_max;
        self.night_lux = p.night_lux;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LampMode {
    White,
    Colour,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LightTarget {
    pub on: bool,
    pub mode: LampMode,
    /// Temperatura de color buscada, antes de recortar al rango de la lámpara.
    pub cct: f64,
    /// La que realmente puede dar la lámpara.
    pub rendered_cct: f64,
    pub brightness: f64,
    pub hsv: Option<Hsv>,
    /// 0 = pleno día, 1 = noche cerrada.
    pub night_blend: f64,
}

/// Convierte el estado del cielo en lo que hay que mandarle a la lámpara.
/// La entrada a la noche se hace con una rampa sobre el logaritmo de la iluminancia,
/// no con un salto: un corte seco al cruzar un umbral es el defecto más reportado
/// en las implementaciones existentes.
pub fn light_target(sky: &SkyLight, cfg: &DaylightConfig) -> LightTarget {
    let night_lux = cfg.night_lux;
    let lux = STARLIGHT_LUX.max(sky.illuminance);
    // Rampa ancha (de ~20x a ~1/2x el umbral) para que el paso a la luz nocturna dure
    // varios minutos y no un instante.
    let hi = (night_lux * 20.0).log10();
    let lo = (night_lux / 2.0).log10();
    let night_blend = ((hi - lux.log10()) / (hi - lo)).clamp(0.0, 1.0);

    let day_brightness = brightness_from_illuminance(
        lux,
        BrightnessMapping { min_pct: cfg.min_brightness, max_pct: cfg.max_brightness, lux_min: cfg.lux_min, lux_max: cfg.lux_max },
    );

    let mut cct = sky.cct;
    let mut brightness = day_brightness;

    match cfg.night_behaviour {
        NightBehaviour::Calido => {
            cct = kelvin((1.0 - night_blend) * mired(sky.cct) + night_blend * mired(cfg.night_cct));
            brightness = (1.0 - night_blend) * day_brightness + night_blend * cfg.night_brightness;
        }
        NightBehaviour::Apagar => {
            brightness = (1.0 - night_blend) * day_brightness + night_blend * cfg.min_brightness;
        }
        NightBehaviour::Fiel => {}
    }

    let on = !(cfg.night_behaviour == NightBehaviour::Apagar && night_blend >= 1.0);

    let white_min = cfg.white_min_k;
    let white_max = cfg.white_max_k;
    let mut mode = LampMode::White;
    let mut hsv = None;
    let mut rendered_cct = cct.max(white_min).min(white_max);
    if cfg.extended_colour && (cct < white_min || cct > white_max) {
        let candidate = cct_to_hsv(cct, cct >= 4000.0);
        if candidate.s >= COLOUR_MIN_SATURATION && brightness >= COLOUR_MIN_BRIGHTNESS {
            mode = LampMode::Colour;
            rendered_cct = cct;
            hsv = Some(Hsv { v: (brightness / 100.0).max(0.01), ..candidate });
        }
    }

    LightTarget { on, mode, cct, rendered_cct, brightness: js::round(brightness * 10.0) / 10.0, hsv, night_blend }
}

/// Nubosidad efectiva a partir de la radiación pronosticada, que es una señal mucho mejor
/// que el porcentaje de nubes (ya integra qué tan espeso está). Se invierte Kasten-Czeplak
/// para obtener la fracción de nubes equivalente y que color y brillo usen la misma variable.
pub fn cloud_from_radiation(shortwave: f64, elevation_deg: f64) -> Option<f64> {
    if shortwave.is_nan() || shortwave < 0.0 || elevation_deg < 1.0 {
        return None;
    }
    let clear_ghi = clear_sky_illuminance(elevation_deg).total / 110.0; // lux → W/m² con eficacia ~110 lm/W
    if clear_ghi < 5.0 {
        return None;
    }
    Some(cloud_from_attenuation(shortwave / clear_ghi, false))
}

/// Cuánto confiar en la nubosidad deducida de la radiación. Con el sol bajo la señal se
/// vuelve ruidosa, así que se desvanece hacia el pronóstico en vez de cambiar de golpe:
/// saltar de una fuente a la otra produce un escalón de luz bien visible al anochecer.
pub fn radiation_confidence(elevation_deg: f64) -> f64 {
    ((elevation_deg - 1.0) / 4.0).clamp(0.0, 1.0)
}

/// Evalúa cielo y objetivo de la lámpara en un solo paso, con la misma configuración.
pub fn evaluate(elevation_deg: f64, cloud_cover: f64, cfg: &DaylightConfig) -> (SkyLight, LightTarget) {
    let sky = sky_light(elevation_deg, if cfg.use_clouds { cloud_cover } else { 0.0 }, cfg.direct_weight, cfg.heavy_clouds);
    let target = light_target(&sky, cfg);
    (sky, target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::close_to;

    /// Referencia: modelo ATMOS (USNO Circular 171) y CCT de Peyvandi et al. 2016.
    const REF: [(f64, f64, f64); 14] = [
        (90.0, 123789.0, 5980.0),
        (60.0, 102945.0, 5854.0),
        (45.0, 80015.0, 5727.0),
        (30.0, 51263.0, 5507.0),
        (20.0, 30505.0, 5269.0),
        (15.0, 20348.0, 5130.0),
        (10.0, 11080.0, 5078.0),
        (5.0, 4085.0, 6100.0),
        (3.0, 2398.0, 8191.0),
        (2.0, 1780.0, 9797.0),
        (0.0, 757.0, 11900.0),
        (-2.0, 169.0, 12800.0),
        (-4.0, 24.4, 13600.0),
        (-6.0, 2.99, 14500.0),
    ];

    fn default() -> DaylightConfig {
        default_daylight()
    }

    fn brightness(lux: f64) -> f64 {
        brightness_from_illuminance(lux, DEFAULT_BRIGHTNESS)
    }

    // --- iluminancia con cielo despejado (ATMOS) ---

    #[test]
    fn reproduce_la_tabla_de_iluminancia_al_1_por_ciento() {
        for (h, lux, _) in REF {
            let got = clear_sky_illuminance(h).total;
            assert!(close_to(got, lux, -(lux * 0.01).log10()), "h={h}: {got} vs {lux}");
        }
    }

    #[test]
    fn el_crepusculo_civil_termina_en_3_lux_y_el_astronomico_es_oscuridad() {
        let civil = clear_sky_illuminance(-6.0).total;
        assert!(civil > 2.5 && civil < 4.0);
        assert!(clear_sky_illuminance(-18.0).total < 0.01);
    }

    #[test]
    fn la_iluminancia_decrece_de_forma_monotona_al_bajar_el_sol() {
        let mut prev = f64::INFINITY;
        for h in (-18..=90).rev() {
            let lux = clear_sky_illuminance(f64::from(h)).total;
            assert!(lux < prev, "h={h}");
            prev = lux;
        }
    }

    #[test]
    fn separa_haz_directo_y_difusa() {
        assert_eq!(clear_sky_illuminance(-6.0).direct, 0.0);
        let alto = clear_sky_illuminance(60.0);
        assert!(alto.direct / alto.total > 0.85);
    }

    // --- temperatura de color del cielo despejado ---

    #[test]
    fn reproduce_el_cct_global_de_referencia_al_2_por_ciento() {
        for (h, _, cct) in REF {
            assert!((global_cct(h) - cct).abs() / cct < 0.02, "h={h}");
        }
    }

    #[test]
    fn el_haz_directo_se_enrojece_cerca_del_horizonte() {
        assert!(direct_beam_cct(2.0) > 1900.0 && direct_beam_cct(2.0) < 2300.0);
        assert!(direct_beam_cct(60.0) > 5300.0);
        let mut prev = 0.0;
        for h in 0..=90 {
            let t = direct_beam_cct(f64::from(h));
            assert!(t >= prev - 1e-9);
            prev = t;
        }
    }

    #[test]
    fn la_luz_global_se_vuelve_mas_azul_al_atardecer_al_reves_que_el_haz() {
        assert!(global_cct(0.0) > global_cct(30.0));
        assert!(direct_beam_cct(2.0) < direct_beam_cct(30.0));
    }

    #[test]
    fn el_minimo_de_la_luz_global_cae_cerca_de_los_10_grados() {
        let (mut min_h, mut min_t) = (0.0, f64::INFINITY);
        for i in 0..=180 {
            let h = f64::from(i) * 0.5;
            let t = global_cct(h);
            if t < min_t {
                (min_h, min_t) = (h, t);
            }
        }
        assert!(min_h > 6.0 && min_h < 14.0);
    }

    #[test]
    fn el_peso_del_sol_directo_decide_si_el_atardecer_es_dorado_o_azul() {
        let ventana_al_sol = clear_sky_cct(2.0, 1.0);
        let equilibrado = clear_sky_cct(2.0, 0.5);
        let sin_sol_directo = clear_sky_cct(2.0, 0.0);
        assert!(ventana_al_sol < 3000.0);
        assert!(sin_sol_directo > 9000.0);
        assert!(equilibrado > ventana_al_sol && equilibrado < sin_sol_directo);
        assert!(equilibrado < 4800.0); // se lee como hora dorada, no como cielo azul
    }

    // --- nubes ---

    #[test]
    fn el_cielo_cubierto_ronda_los_6500_k() {
        assert_eq!(overcast_cct(45.0), 6500.0);
        assert_eq!(overcast_cct(10.0), 6500.0);
        assert!(overcast_cct(0.0) > 8000.0);
    }

    #[test]
    fn kasten_czeplak_sin_nubes_no_atenua_y_cubierto_deja_27_por_ciento() {
        assert!(close_to(cloud_attenuation(0.0, false), 1.0, 2.0));
        assert!(close_to(cloud_attenuation(1.0, false), 0.27, 1.0));
        assert!(cloud_attenuation(0.5, false) > 0.9); // media nubosidad casi no atenúa
        assert!(cloud_attenuation(1.0, true) < cloud_attenuation(1.0, false));
    }

    #[test]
    fn nublado_enfria_el_color_y_oscurece_y_el_efecto_sobre_el_color_es_tardio() {
        let claro = sky_light(20.0, 0.0, 0.5, false);
        let medio = sky_light(20.0, 0.5, 0.5, false);
        let cubierto = sky_light(20.0, 1.0, 0.5, false);
        assert!(cubierto.illuminance < claro.illuminance * 0.35);
        assert!(cubierto.cct > 6000.0);
        assert!((medio.cct - claro.cct).abs() < (cubierto.cct - claro.cct).abs());
    }

    #[test]
    fn la_nubosidad_deducida_de_la_radiacion_coincide_con_la_que_la_produjo() {
        for c in [0.0, 0.3, 0.6, 0.9, 1.0] {
            let h = 40.0;
            let ghi = (clear_sky_illuminance(h).total / 110.0) * cloud_attenuation(c, false);
            assert!(close_to(cloud_from_radiation(ghi, h).unwrap(), c, 1.0), "c={c}");
        }
        assert_eq!(cloud_from_radiation(100.0, 0.5), None); // sol bajo el horizonte: no hay señal
    }

    // --- brillo ---

    #[test]
    fn el_brillo_es_logaritmico_monotono_y_respeta_los_topes() {
        assert_eq!(brightness(0.001), 2.0);
        assert_eq!(brightness(1e6), 100.0);
        assert!(close_to(brightness(10.0), 2.0, 5.0));
        assert!(close_to(brightness(10_000.0), 100.0, 5.0));
        // 316 lux es la mitad de las tres décadas: tiene que caer cerca del 50%
        assert!(brightness(316.0) > 45.0 && brightness(316.0) < 55.0);
        let mut prev = -1.0;
        for i in -30..=60 {
            let b = brightness(10f64.powf(f64::from(i) / 10.0));
            assert!(b >= prev);
            prev = b;
        }
    }

    // --- objetivo para la lámpara ---

    #[test]
    fn al_mediodia_despejado_da_luz_blanca_fria_y_brillante() {
        let (_, t) = evaluate(60.0, 0.0, &default());
        assert!(t.on);
        assert_eq!(t.mode, LampMode::White);
        assert_eq!(t.brightness, 100.0);
        assert!(t.rendered_cct > 5000.0);
    }

    #[test]
    fn la_hora_dorada_con_ventana_al_sol_da_luz_calida_con_el_minimo_a_2_grados() {
        let cfg = DaylightConfig { direct_weight: 1.0, ..default() };
        let dorada = evaluate(2.0, 0.0, &cfg).1;
        assert!(dorada.cct < 3000.0 && dorada.cct > 2500.0);
        // Lo más cálido no es en el horizonte: ahí el haz ya está casi extinguido y manda el cielo.
        assert!(evaluate(0.0, 0.0, &cfg).1.cct > dorada.cct);
        assert!(evaluate(20.0, 0.0, &cfg).1.cct > dorada.cct);
    }

    // El mapeo a la lámpara se prueba con un cielo explícito: así no depende de que la
    // física llegue justo a esos valores.
    fn cielo(cct: f64, illuminance: f64) -> SkyLight {
        SkyLight { elevation: 10.0, cloud_cover: 0.0, illuminance, clear_illuminance: illuminance, cct, phase: SkyPhase::Dia }
    }

    fn con_color() -> DaylightConfig {
        DaylightConfig { extended_colour: true, ..default() }
    }

    #[test]
    fn con_modo_color_un_naranja_bien_saturado_va_como_color() {
        let t = light_target(&cielo(2100.0, 5000.0), &con_color());
        assert_eq!(t.mode, LampMode::Colour);
        assert_eq!(t.rendered_cct, 2100.0);
        let h = t.hsv.unwrap().h;
        assert!(h > 20.0 && h < 40.0);
    }

    // El fallo real que se vio en las lámparas: un celeste pálido en modo color queda violeta
    // y oscuro porque los canales rojo y verde se cortan antes que el azul.
    #[test]
    fn nunca_manda_un_color_casi_blanco_al_modo_color() {
        let t = light_target(&cielo(9000.0, 1000.0), &con_color());
        assert_eq!(t.mode, LampMode::White);
        assert_eq!(t.rendered_cct, 6500.0);
    }

    #[test]
    fn tampoco_usa_modo_color_si_el_brillo_es_demasiado_bajo() {
        assert_eq!(light_target(&cielo(2100.0, 5000.0), &con_color()).mode, LampMode::Colour);
        let tenue = DaylightConfig { max_brightness: 15.0, min_brightness: 10.0, ..con_color() };
        assert_eq!(light_target(&cielo(2100.0, 5000.0), &tenue).mode, LampMode::White);
    }

    #[test]
    fn con_modo_color_desactivado_todo_va_por_el_canal_blanco() {
        assert_eq!(light_target(&cielo(2100.0, 5000.0), &default()).mode, LampMode::White);
        assert_eq!(light_target(&cielo(9000.0, 1000.0), &default()).mode, LampMode::White);
    }

    #[test]
    fn cuando_ya_esta_oscuro_el_modo_calido_gana_sobre_el_azul_del_cielo() {
        let t = light_target(&cielo(9000.0, 20.0), &default());
        assert!(t.night_blend > 0.0);
        assert!(t.cct < 9000.0);
        let fiel = DaylightConfig { night_behaviour: NightBehaviour::Fiel, ..default() };
        assert_eq!(light_target(&cielo(9000.0, 20.0), &fiel).cct, 9000.0);
    }

    #[test]
    fn sin_modo_color_extendido_recorta_al_rango_del_canal_blanco() {
        let cfg = DaylightConfig { extended_colour: false, ..default() };
        assert_eq!(light_target(&cielo(2100.0, 5000.0), &cfg).rendered_cct, 2700.0);
        assert_eq!(light_target(&cielo(9000.0, 5000.0), &cfg).rendered_cct, 6500.0);
        assert_eq!(light_target(&cielo(2100.0, 5000.0), &cfg).mode, LampMode::White);
    }

    #[test]
    fn el_brillo_acompana_al_del_cielo_pero_nunca_baja_de_lo_usable() {
        let cfg = default();
        assert_eq!(light_target(&cielo(5000.0, 20_000.0), &cfg).brightness, 100.0);
        // Con el perfil "ambiente" el piso es alto a propósito: es luz para un ambiente.
        let tenue = light_target(&cielo(5000.0, 1.0), &cfg).brightness;
        assert!(tenue >= cfg.min_brightness && tenue < 100.0);
        let medio = light_target(&cielo(5000.0, 300.0), &cfg).brightness;
        assert!(medio > tenue && medio < 100.0);
    }

    #[test]
    fn el_perfil_fiel_deja_que_la_lampara_se_apague_casi_del_todo() {
        let fiel = default().with_profile(BRIGHTNESS_FIEL);
        assert!(light_target(&cielo(5000.0, 1.0), &fiel).brightness < 10.0);
        assert_eq!(light_target(&cielo(5000.0, 20_000.0), &fiel).brightness, 100.0);
    }

    #[test]
    fn entra_en_la_noche_sin_escalones_con_cualquiera_de_los_dos_perfiles() {
        for perfil in [default(), default().with_profile(BRIGHTNESS_FIEL)] {
            let brillos: Vec<f64> = (0..=56).map(|i| evaluate(2.0 - f64::from(i) * 0.25, 0.0, &perfil).1.brightness).collect();
            for w in brillos.windows(2) {
                assert!((w[1] - w[0]).abs() < 6.0);
            }
        }
    }

    #[test]
    fn con_el_perfil_fiel_el_brillo_baja_de_forma_monotona_al_caer_el_sol() {
        let fiel = default().with_profile(BRIGHTNESS_FIEL);
        let mut prev = f64::INFINITY;
        for i in 0..=56 {
            let b = evaluate(2.0 - f64::from(i) * 0.25, 0.0, &fiel).1.brightness;
            assert!(b <= prev + 0.2);
            prev = b;
        }
    }

    #[test]
    fn de_noche_queda_una_luz_calida_con_la_que_se_puede_ver() {
        let cfg = default();
        let (_, t) = evaluate(-14.0, 0.0, &cfg);
        assert!(t.on);
        assert_eq!(t.night_blend, 1.0);
        assert!(close_to(t.cct, cfg.night_cct, -2.0));
        assert!(close_to(t.brightness, cfg.night_brightness, 0.0));
        assert!(t.brightness > 40.0); // es iluminación de interior, tiene que servir
        assert_eq!(t.mode, LampMode::White); // el canal blanco da mucha más luz que el modo color
    }

    #[test]
    fn de_noche_el_modo_fiel_sigue_al_cielo_y_queda_frio() {
        let cfg = DaylightConfig { night_behaviour: NightBehaviour::Fiel, ..default() };
        assert!(evaluate(-14.0, 0.0, &cfg).1.cct > 9000.0);
    }

    #[test]
    fn de_noche_el_modo_apagar_apaga() {
        let cfg = DaylightConfig { night_behaviour: NightBehaviour::Apagar, ..default() };
        assert!(!evaluate(-14.0, 0.0, &cfg).1.on);
        assert!(evaluate(30.0, 0.0, &cfg).1.on);
    }

    #[test]
    fn clasifica_las_fases_segun_los_umbrales_estandar() {
        assert_eq!(sky_phase(30.0), SkyPhase::Dia);
        assert_eq!(sky_phase(3.0), SkyPhase::Dorada);
        assert_eq!(sky_phase(-3.0), SkyPhase::Civil);
        assert_eq!(sky_phase(-9.0), SkyPhase::Nautico);
        assert_eq!(sky_phase(-15.0), SkyPhase::Astronomico);
        assert_eq!(sky_phase(-30.0), SkyPhase::Noche);
    }

    // --- continuidad del modelo ---

    #[test]
    fn la_confianza_en_la_radiacion_se_desvanece_con_el_sol_bajo() {
        assert_eq!(radiation_confidence(0.0), 0.0);
        assert_eq!(radiation_confidence(1.0), 0.0);
        assert!(close_to(radiation_confidence(3.0), 0.5, 5.0));
        assert_eq!(radiation_confidence(5.0), 1.0);
        assert_eq!(radiation_confidence(40.0), 1.0);
    }

    #[test]
    fn el_disco_solar_hace_que_el_haz_aparezca_de_a_poco() {
        assert_eq!(sun_disc_fraction(-1.0), 0.0);
        assert!(close_to(sun_disc_fraction(0.0), 0.5, 5.0));
        assert_eq!(sun_disc_fraction(1.0), 1.0);
    }

    #[test]
    fn no_hay_saltos_bruscos_de_color_ni_de_brillo_al_moverse_el_sol() {
        for direct_weight in [0.0, 0.5, 1.0] {
            let cfg = DaylightConfig { direct_weight, ..default() };
            let (_, inicio) = evaluate(-8.0, 0.0, &cfg);
            let (mut prev_m, mut prev_b) = (1e6 / inicio.cct, inicio.brightness);
            let mut h = -8.0;
            while h <= 60.0 {
                let (_, target) = evaluate(h, 0.0, &cfg);
                let m = 1e6 / target.cct;
                // 0.05° de sol son unos 12 segundos de reloj.
                assert!((m - prev_m).abs() < 20.0, "h={h}");
                assert!((target.brightness - prev_b).abs() < 2.0, "h={h}");
                (prev_m, prev_b) = (m, target.brightness);
                h += 0.05;
            }
        }
    }

    // --- rango del canal blanco configurable ---

    #[test]
    fn el_recorte_sigue_al_extremo_calido_que_se_configure() {
        let con = |k: f64| DaylightConfig { white_min_k: k, ..default() };
        assert_eq!(light_target(&cielo(2500.0, 5000.0), &con(2700.0)).rendered_cct, 2700.0);
        assert_eq!(light_target(&cielo(2500.0, 5000.0), &con(3000.0)).rendered_cct, 3000.0);
        assert_eq!(light_target(&cielo(2850.0, 5000.0), &con(3000.0)).rendered_cct, 3000.0);
        assert_eq!(light_target(&cielo(2850.0, 5000.0), &con(2700.0)).rendered_cct, 2850.0);
    }

    #[test]
    fn con_3000_k_de_extremo_calido_el_modo_color_arranca_antes() {
        let con = |k: f64| DaylightConfig { white_min_k: k, ..con_color() };
        assert_eq!(light_target(&cielo(2850.0, 5000.0), &con(2700.0)).mode, LampMode::White);
        assert_eq!(light_target(&cielo(2850.0, 5000.0), &con(3000.0)).mode, LampMode::Colour);
    }
}
