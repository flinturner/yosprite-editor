use yoyopix_core::{Palette, PaletteEntry, Rgba};
use crate::IoResult;

/// Parse a GIMP Palette (.gpl) file from bytes.
/// Returns the palette and the palette name.
pub fn import_gpl_from_bytes(data: &[u8]) -> IoResult<(Palette, String)> {
    let text = std::str::from_utf8(data)
        .map_err(|e| crate::IoError::UnsupportedFormat(format!("Invalid UTF-8: {}", e)))?;

    let mut lines = text.lines();

    // First line must be "GIMP Palette"
    let first = lines.next().unwrap_or("").trim();
    if first != "GIMP Palette" {
        return Err(crate::IoError::UnsupportedFormat(
            "Not a GIMP Palette file (missing 'GIMP Palette' header)".into(),
        ));
    }

    let mut name = String::from("Untitled");
    let mut entries = Vec::new();

    for line in lines {
        let line = line.trim();

        // Skip empty lines and comments
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        // Parse header fields
        if let Some(val) = line.strip_prefix("Name:") {
            name = val.trim().to_string();
            continue;
        }
        if line.starts_with("Columns:") {
            continue; // We don't use columns info
        }

        // Parse color line: "R G B\tname" or "R G B  name"
        // Use split_whitespace to handle multiple spaces between values
        let mut tokens = line.split_whitespace();
        let r_str = match tokens.next() {
            Some(s) => s,
            None => continue,
        };
        let g_str = match tokens.next() {
            Some(s) => s,
            None => continue,
        };
        let b_str = match tokens.next() {
            Some(s) => s,
            None => continue,
        };

        let r: u8 = match r_str.parse() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let g: u8 = match g_str.parse() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let b: u8 = match b_str.parse() {
            Ok(v) => v,
            Err(_) => continue,
        };

        // Remaining tokens form the color name
        let remaining: String = tokens.collect::<Vec<&str>>().join(" ");
        let color_name = if remaining.is_empty() {
            None
        } else {
            Some(remaining)
        };

        entries.push(PaletteEntry {
            color: Rgba::new(r, g, b, 255),
            name: color_name,
        });

        if entries.len() >= 256 {
            break;
        }
    }

    Ok((Palette::from_entries(entries), name))
}

/// Export a palette to GIMP Palette (.gpl) format.
pub fn export_gpl_to_bytes(palette: &Palette, name: &str) -> Vec<u8> {
    let mut out = String::new();
    out.push_str("GIMP Palette\n");
    out.push_str(&format!("Name: {}\n", name));
    out.push_str("Columns: 16\n");
    out.push_str("#\n");

    for entry in palette.entries() {
        let c = entry.color;
        // Skip fully transparent entries at the end
        let color_name = entry.name.as_deref().unwrap_or("Untitled");
        out.push_str(&format!("{:>3} {:>3} {:>3}\t{}\n", c.r, c.g, c.b, color_name));
    }

    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_gpl() {
        let pal = Palette::from_entries(vec![
            PaletteEntry { color: Rgba::rgb(255, 0, 0), name: Some("Red".into()) },
            PaletteEntry { color: Rgba::rgb(0, 255, 0), name: Some("Green".into()) },
            PaletteEntry { color: Rgba::rgb(0, 0, 255), name: Some("Blue".into()) },
        ]);

        let bytes = export_gpl_to_bytes(&pal, "Test Palette");
        let (loaded, loaded_name) = import_gpl_from_bytes(&bytes).unwrap();

        assert_eq!(loaded_name, "Test Palette");
        assert_eq!(loaded.get_color(0), Rgba::rgb(255, 0, 0));
        assert_eq!(loaded.get_color(1), Rgba::rgb(0, 255, 0));
        assert_eq!(loaded.get_color(2), Rgba::rgb(0, 0, 255));
    }

    #[test]
    fn parse_standard_gpl() {
        let gpl = b"GIMP Palette\nName: My Colors\nColumns: 8\n#\n255   0   0\tRed\n  0 255   0\tGreen\n  0   0 255\tBlue\n";
        let (pal, name) = import_gpl_from_bytes(gpl).unwrap();
        assert_eq!(name, "My Colors");
        assert_eq!(pal.get_color(0), Rgba::rgb(255, 0, 0));
        assert_eq!(pal.get_color(1), Rgba::rgb(0, 255, 0));
        assert_eq!(pal.get_color(2), Rgba::rgb(0, 0, 255));
        assert_eq!(pal.get(0).unwrap().name.as_deref(), Some("Red"));
    }

    #[test]
    fn reject_invalid_header() {
        let result = import_gpl_from_bytes(b"Not a palette");
        assert!(result.is_err());
    }
}
