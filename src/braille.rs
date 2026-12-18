//! Previsualización Unicode Braille (U+2800..U+28FF) en `std` puro: cada carácter
//! representa 2×4 subpíxeles de la silueta (respetando `cut=`).

use crate::geom::{coverage, Grid, Scene};

/// Bits de punto Braille para (columna, fila) dentro de la celda 2×4.
const DOT: [[u8; 4]; 2] = [[0x01, 0x02, 0x04, 0x40], [0x08, 0x10, 0x20, 0x80]];

/// Rasteriza la silueta a `cols` caracteres de ancho (p. ej. 40 → 80 subpíxeles).
pub fn render_braille(s: &Scene, cols: usize) -> String {
    let cols = cols.clamp(4, 400);
    let dots_w = cols * 2;
    let cell = s.w / dots_w as f64;
    let rows = ((s.h / cell) / 4.0).ceil().max(1.0) as usize;
    let g = Grid {
        ox: 0.0,
        oy: 0.0,
        cell,
        cols: dots_w,
        rows: rows * 4,
    };
    let cov = coverage(s, &g);
    let mut out = String::with_capacity(rows * (cols * 3 + 1));
    for r in 0..rows {
        for c in 0..cols {
            let mut bits = 0u8;
            for (dx, col) in DOT.iter().enumerate() {
                for (dy, &bit) in col.iter().enumerate() {
                    if cov[(r * 4 + dy) * dots_w + c * 2 + dx] != 0 {
                        bits |= bit;
                    }
                }
            }
            out.push(char::from_u32(0x2800 + u32::from(bits)).unwrap_or(' '));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsl::parse;

    #[test]
    fn renders_disc_with_hole() {
        let s = parse("vb 100 100\nc a 50 50 45\nc h 50 50 20 cut=a").unwrap();
        let b = render_braille(&s, 40);
        let lines: Vec<&str> = b.lines().collect();
        assert_eq!(lines.len(), 20);
        assert!(lines.iter().all(|l| l.chars().count() == 40));
        assert!(b.chars().all(|c| c == '\n' || ('\u{2800}'..='\u{28FF}').contains(&c)));
        // Centro vacío (hueco), anillo lleno.
        let mid: Vec<char> = lines[10].chars().collect();
        assert_eq!(mid[20], '\u{2800}');
        assert_eq!(mid[5], '\u{28FF}');
        // Esquinas vacías.
        assert_eq!(lines[0].chars().next(), Some('\u{2800}'));
    }
}
