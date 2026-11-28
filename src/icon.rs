//! Ícono de la aplicación (se dibuja en código para no depender de archivos).

/// RGBA de n×n: círculo con degradado violeta, una batuta de director y dos ondas de sonido saliendo de su punta.
pub fn rgba(n: usize) -> Vec<u8> {
    let mut out = vec![0u8; n * n * 4];
    let sc = n as f32 / 64.0;
    let ss = 4; // supermuestreo para bordes suaves
    // batuta: del mango (abajo a la izquierda) a la punta, cada vez más fina
    let (gx, gy, tx, ty) = (-15.0f32, 15.0f32, 4.0f32, -4.0f32);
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
                    let (dx, dy) = (tx - gx, ty - gy);
                    let u = (((px - gx) * dx + (py - gy) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                    let dist = ((px - gx - u * dx).powi(2) + (py - gy - u * dy).powi(2)).sqrt();
                    let stick = dist < 2.4 - 1.1 * u;
                    let grip = ((px - gx).powi(2) + (py - gy).powi(2)).sqrt() < 4.6;
                    // ondas: arcos centrados en la punta, abiertos hacia arriba a la derecha (±42°)
                    let (wx, wy) = (px - tx, -(py - ty));
                    let r = (wx * wx + wy * wy).sqrt();
                    let ang = wy.atan2(wx).to_degrees();
                    let wave = |radius: f32| {
                        let w = 1.7;
                        if (ang - 45.0).abs() <= 42.0 && (r - radius).abs() < w {
                            return true;
                        }
                        // extremos redondeados
                        [3.0f32, 87.0].iter().any(|a| {
                            let (ex, ey) = (radius * a.to_radians().cos(), radius * a.to_radians().sin());
                            ((wx - ex).powi(2) + (wy - ey).powi(2)).sqrt() < w
                        })
                    };
                    if stick || grip || wave(8.0) || wave(14.5) {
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

fn png_bytes(size: usize) -> anyhow::Result<Vec<u8>> {
    let mut buf = Vec::new();
    let mut enc = png::Encoder::new(&mut buf, size as u32, size as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&rgba(size))?;
    Ok(buf)
}

/// Ícono de Windows (.ico) con varios tamaños, cada uno como PNG (válido desde Windows Vista).
pub fn write_ico(path: &std::path::Path) -> anyhow::Result<()> {
    let sizes = [16usize, 24, 32, 48, 64, 128, 256];
    let images: Vec<Vec<u8>> = sizes.iter().map(|s| png_bytes(*s)).collect::<anyhow::Result<_>>()?;
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len();
    for (s, img) in sizes.iter().zip(&images) {
        let dim = if *s >= 256 { 0 } else { *s as u8 }; // 0 significa 256
        out.extend_from_slice(&[dim, dim, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // planos
        out.extend_from_slice(&32u16.to_le_bytes()); // bits por píxel
        out.extend_from_slice(&(img.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += img.len();
    }
    for img in &images {
        out.extend_from_slice(img);
    }
    std::fs::write(path, out)?;
    Ok(())
}

/// `orquesta icon <archivo> [tamaño]`: PNG del tamaño pedido, o un .ico completo si el archivo termina en .ico.
pub fn write_any(path: &std::path::Path, size: usize) -> anyhow::Result<()> {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ico")) { write_ico(path) } else { write_png(path, size) }
}
