//! Ícono de la aplicación (se dibuja en código para no depender de archivos).

/// RGBA de n×n: círculo con degradado violeta, una batuta y pulsos (orquesta).
pub fn rgba(n: usize) -> Vec<u8> {
    let mut out = vec![0u8; n * n * 4];
    let sc = n as f32 / 64.0;
    let ss = 4; // supermuestreo para bordes suaves
    for y in 0..n {
        for x in 0..n {
            let mut hits = 0.0f32;
            let mut col = [0.0f32; 3];
            for sy in 0..ss {
                for sx in 0..ss {
                    let px = (x as f32 + (sx as f32 + 0.5) / ss as f32) / sc - 32.0;
                    let py = (y as f32 + (sy as f32 + 0.5) / ss as f32) / sc - 32.0;
                    if (px * px + py * py).sqrt() > 29.5 {
                        continue;
                    }
                    let t = ((px + py) / 60.0 + 0.5).clamp(0.0, 1.0);
                    let mut c = [118.0 + 90.0 * t, 98.0 - 20.0 * t, 245.0 - 15.0 * t];
                    // batuta: segmento de (-13,13) a (13,-13)
                    let (ax, ay, bx, by) = (-13.0f32, 13.0f32, 13.0f32, -13.0f32);
                    let (dx, dy) = (bx - ax, by - ay);
                    let tt = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                    let dist = ((px - ax - tt * dx).powi(2) + (py - ay - tt * dy).powi(2)).sqrt();
                    let grip = ((px + 13.0).powi(2) + (py - 13.0).powi(2)).sqrt() < 4.2;
                    let tip = ((px - 13.0).powi(2) + (py + 13.0).powi(2)).sqrt() < 2.6;
                    // pulsos (arcos) alrededor de la punta
                    let rt = ((px - 13.0).powi(2) + (py + 13.0).powi(2)).sqrt();
                    let ang_ok = px < 13.0 + 2.0 && py > -13.0 - 2.0 || (px - 13.0) < -(py + 13.0) * 0.2;
                    let arc = ang_ok && (((rt - 8.0).abs() < 1.3) || ((rt - 13.5).abs() < 1.3)) && px < 10.0 && py > -10.0;
                    if dist < 1.9 || grip || tip || arc {
                        c = [255.0, 255.0, 255.0];
                    }
                    for k in 0..3 {
                        col[k] += c[k];
                    }
                    hits += 1.0;
                }
            }
            if hits > 0.0 {
                let i = (y * n + x) * 4;
                for k in 0..3 {
                    out[i + k] = (col[k] / hits) as u8;
                }
                out[i + 3] = (255.0 * hits / (ss * ss) as f32) as u8;
            }
        }
    }
    out
}

pub fn write_png(path: &std::path::Path, size: usize) -> anyhow::Result<()> {
    let f = std::fs::File::create(path)?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), size as u32, size as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&rgba(size))?;
    Ok(())
}
