//! QR como data URL PNG, igual que `QRCode.toDataURL(text, { width: 320, margin: 1 })`.

use base64::Engine;
use qrcode::{Color, EcLevel, QrCode};

pub fn data_url(text: &str, width: u32, margin: u32) -> Result<String, String> {
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M).map_err(|e| e.to_string())?;
    let size = code.width() as u32;
    let modules = code.to_colors();
    // Mismo escalado que node-qrcode: módulos de ancho fraccionario para llegar justo a `width`.
    let total = size + 2 * margin;
    let scale = if width >= total { f64::from(width) / f64::from(total) } else { 4.0 };
    let symbol = (f64::from(total) * scale).floor() as u32;
    let scaled_margin = f64::from(margin) * scale;
    let mut pixels = Vec::with_capacity((symbol * symbol) as usize);
    for i in 0..symbol {
        for j in 0..symbol {
            let (fi, fj) = (f64::from(i), f64::from(j));
            let inside = fi >= scaled_margin
                && fj >= scaled_margin
                && fi < f64::from(symbol) - scaled_margin
                && fj < f64::from(symbol) - scaled_margin;
            let dark = inside && {
                let row = (((fi - scaled_margin) / scale).floor() as u32).min(size - 1);
                let col = (((fj - scaled_margin) / scale).floor() as u32).min(size - 1);
                modules[(row * size + col) as usize] == Color::Dark
            };
            pixels.push(if dark { 0u8 } else { 255u8 });
        }
    }
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, symbol, symbol);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(&pixels).map_err(|e| e.to_string())?;
    }
    Ok(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn genera_un_png_del_ancho_pedido() {
        let url = super::data_url("tuyaSmart--qrLogin?token=abc123", 320, 1).unwrap();
        let png = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, url.strip_prefix("data:image/png;base64,").unwrap())
            .unwrap();
        let decoder = png::Decoder::new(std::io::Cursor::new(png));
        let reader = decoder.read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (320, 320));
    }
}
