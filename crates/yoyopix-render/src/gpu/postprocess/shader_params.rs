//! Parse `@slider` and `@builtin` annotations from WGSL shader source,
//! and extract the uniform struct layout for dynamic uniform buffer creation.

/// A user-defined slider extracted from `// @slider name min max default "Label"`.
#[derive(Clone, Debug)]
pub struct SliderDef {
    pub field_name: String,
    pub label: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
}

/// A built-in value auto-filled by the engine: `// @builtin name`.
/// Recognized builtins: `time`, `resolution`, `frame_count`.
#[derive(Clone, Debug)]
pub struct BuiltinDef {
    pub field_name: String,
}

/// WGSL field type (only the types relevant for uniform parameters).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldType {
    F32,
    Vec2F32,
    Vec3F32,
    Vec4F32,
}

impl FieldType {
    /// Size in bytes.
    pub fn size(self) -> usize {
        match self {
            Self::F32 => 4,
            Self::Vec2F32 => 8,
            Self::Vec3F32 => 12,
            Self::Vec4F32 => 16,
        }
    }

    /// Alignment in bytes (WGSL rules).
    pub fn align(self) -> usize {
        match self {
            Self::F32 => 4,
            Self::Vec2F32 => 8,
            Self::Vec3F32 => 16,
            Self::Vec4F32 => 16,
        }
    }
}

/// A single field in the parsed uniform struct.
#[derive(Clone, Debug)]
pub struct UniformField {
    pub name: String,
    pub ty: FieldType,
    pub offset: usize,
    pub size: usize,
}

/// Result of parsing a shader source for annotations + struct layout.
#[derive(Clone, Debug)]
pub struct ParsedShaderParams {
    pub sliders: Vec<SliderDef>,
    pub builtins: Vec<BuiltinDef>,
    pub fields: Vec<UniformField>,
    /// Total byte size of the struct, rounded up to 16-byte alignment.
    pub struct_size: usize,
}

impl ParsedShaderParams {
    /// Find a field by name and return its byte offset, or None.
    pub fn field_offset(&self, name: &str) -> Option<usize> {
        self.fields.iter().find(|f| f.name == name).map(|f| f.offset)
    }

    /// Find a field by name.
    pub fn field(&self, name: &str) -> Option<&UniformField> {
        self.fields.iter().find(|f| f.name == name)
    }

    /// Build a raw byte buffer with slider values and builtins filled in.
    /// `slider_values` maps field_name → current value.
    /// `builtins` maps builtin name → value(s) to write.
    pub fn build_uniform_bytes(
        &self,
        slider_values: &std::collections::HashMap<String, f32>,
        time: f32,
        frame_count: f32,
        resolution: [f32; 2],
    ) -> Vec<u8> {
        let mut data = vec![0u8; self.struct_size];

        // Fill slider values
        for slider in &self.sliders {
            if let Some(field) = self.field(&slider.field_name) {
                let val = slider_values.get(&slider.field_name)
                    .copied()
                    .unwrap_or(slider.default);
                if field.ty == FieldType::F32 {
                    write_f32(&mut data, field.offset, val);
                }
            }
        }

        // Fill builtins
        for builtin in &self.builtins {
            if let Some(field) = self.field(&builtin.field_name) {
                match builtin.field_name.as_str() {
                    "time" => {
                        if field.ty == FieldType::F32 {
                            write_f32(&mut data, field.offset, time);
                        }
                    }
                    "frame_count" => {
                        if field.ty == FieldType::F32 {
                            write_f32(&mut data, field.offset, frame_count);
                        }
                    }
                    "resolution" => {
                        if field.ty == FieldType::Vec2F32 {
                            write_f32(&mut data, field.offset, resolution[0]);
                            write_f32(&mut data, field.offset + 4, resolution[1]);
                        }
                    }
                    _ => {}
                }
            }
        }

        data
    }
}

fn write_f32(data: &mut [u8], offset: usize, value: f32) {
    if offset + 4 <= data.len() {
        data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
}

/// Parse a WGSL shader source for `@slider`, `@builtin` annotations and uniform struct layout.
pub fn parse_shader_params(wgsl_source: &str) -> ParsedShaderParams {
    let sliders = parse_slider_annotations(wgsl_source);
    let builtins = parse_builtin_annotations(wgsl_source);
    let (fields, struct_size) = parse_uniform_struct(wgsl_source);

    ParsedShaderParams {
        sliders,
        builtins,
        fields,
        struct_size,
    }
}

/// Parse `// @slider field_name min max default "Label"` lines.
fn parse_slider_annotations(source: &str) -> Vec<SliderDef> {
    let mut result = Vec::new();

    for line in source.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("//") {
            continue;
        }
        let comment = trimmed.trim_start_matches('/').trim();
        if !comment.starts_with("@slider") {
            continue;
        }
        let rest = comment["@slider".len()..].trim();

        // Parse: field_name min max default "Label"
        let mut parts = Vec::new();
        let mut label = String::new();
        let mut in_quotes = false;
        let mut current = String::new();

        for ch in rest.chars() {
            if ch == '"' {
                if in_quotes {
                    label = current.clone();
                    current.clear();
                    in_quotes = false;
                } else {
                    in_quotes = true;
                    current.clear();
                }
            } else if in_quotes {
                current.push(ch);
            } else if ch.is_whitespace() {
                if !current.is_empty() {
                    parts.push(current.clone());
                    current.clear();
                }
            } else {
                current.push(ch);
            }
        }
        if !current.is_empty() {
            parts.push(current);
        }

        if parts.len() >= 4 {
            let field_name = parts[0].clone();
            let min = parts[1].parse::<f32>().unwrap_or(0.0);
            let max = parts[2].parse::<f32>().unwrap_or(1.0);
            let default = parts[3].parse::<f32>().unwrap_or(0.5);
            if label.is_empty() {
                label = field_name.clone();
            }
            result.push(SliderDef {
                field_name,
                label,
                min,
                max,
                default,
            });
        }
    }

    result
}

/// Parse `// @builtin field_name` lines.
fn parse_builtin_annotations(source: &str) -> Vec<BuiltinDef> {
    let mut result = Vec::new();

    for line in source.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("//") {
            continue;
        }
        let comment = trimmed.trim_start_matches('/').trim();
        if !comment.starts_with("@builtin") {
            continue;
        }
        // Skip WGSL's actual @builtin(position) etc — those have parens
        if comment.contains('(') {
            continue;
        }
        let rest = comment["@builtin".len()..].trim();
        let field_name = rest.split_whitespace().next().unwrap_or("").to_string();
        if !field_name.is_empty() {
            result.push(BuiltinDef { field_name });
        }
    }

    result
}

/// Parse the first `struct ... { ... }` block that looks like a uniform struct.
/// Returns (fields, total_struct_size).
fn parse_uniform_struct(source: &str) -> (Vec<UniformField>, usize) {
    // Find the struct block bound to a uniform binding.
    // Look for `var<uniform> params:` to find the struct type name.
    let struct_name = find_uniform_struct_name(source);

    // Find the struct definition
    let struct_body = match &struct_name {
        Some(name) => find_struct_body(source, name),
        None => find_first_struct_body(source),
    };

    let body = match struct_body {
        Some(b) => b,
        None => return (Vec::new(), 16), // minimum 16 bytes
    };

    // Parse fields
    let mut fields = Vec::new();
    let mut offset: usize = 0;

    for line in body.lines() {
        let trimmed = line.trim().trim_end_matches(',');
        if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with('}') {
            continue;
        }

        // Parse "name: type"
        if let Some((name, ty_str)) = trimmed.split_once(':') {
            let name = name.trim().to_string();
            let ty_str = ty_str.trim().trim_end_matches(',');

            if let Some(ty) = parse_field_type(ty_str) {
                // Align offset
                let align = ty.align();
                offset = (offset + align - 1) & !(align - 1);

                fields.push(UniformField {
                    name,
                    ty,
                    offset,
                    size: ty.size(),
                });

                offset += ty.size();
            }
        }
    }

    // Round up to 16-byte alignment (WGSL struct alignment rule)
    let struct_size = ((offset + 15) / 16) * 16;
    let struct_size = struct_size.max(16); // minimum 16 bytes

    (fields, struct_size)
}

/// Find the struct type name from `var<uniform> params: TypeName`.
fn find_uniform_struct_name(source: &str) -> Option<String> {
    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed.contains("var<uniform>") {
            // Extract the type after the colon
            if let Some(after_colon) = trimmed.split(':').nth(1) {
                let ty = after_colon.trim().trim_end_matches(';').trim();
                if !ty.is_empty() {
                    return Some(ty.to_string());
                }
            }
        }
    }
    None
}

/// Find the body of a struct by name.
fn find_struct_body(source: &str, name: &str) -> Option<String> {
    let pattern = format!("struct {}", name);
    let start = source.find(&pattern)?;
    let brace_start = source[start..].find('{')?;
    let abs_start = start + brace_start + 1;
    let brace_end = source[abs_start..].find('}')?;
    Some(source[abs_start..abs_start + brace_end].to_string())
}

/// Find the body of the first struct in the source.
fn find_first_struct_body(source: &str) -> Option<String> {
    let start = source.find("struct ")?;
    let brace_start = source[start..].find('{')?;
    let abs_start = start + brace_start + 1;
    let brace_end = source[abs_start..].find('}')?;
    Some(source[abs_start..abs_start + brace_end].to_string())
}

/// Parse a WGSL type string into a FieldType.
fn parse_field_type(ty_str: &str) -> Option<FieldType> {
    let ty = ty_str.trim();
    match ty {
        "f32" => Some(FieldType::F32),
        "vec2<f32>" => Some(FieldType::Vec2F32),
        "vec3<f32>" => Some(FieldType::Vec3F32),
        "vec4<f32>" => Some(FieldType::Vec4F32),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_slider_annotation() {
        let source = r#"
// @slider curvature 0.0 1.0 0.3 "Screen Curvature"
// @slider glow 0.0 2.0 0.4 "Glow"
struct Params {
    curvature: f32,
    glow: f32,
};
"#;
        let parsed = parse_shader_params(source);
        assert_eq!(parsed.sliders.len(), 2);
        assert_eq!(parsed.sliders[0].field_name, "curvature");
        assert_eq!(parsed.sliders[0].label, "Screen Curvature");
        assert!((parsed.sliders[0].min - 0.0).abs() < 0.001);
        assert!((parsed.sliders[0].max - 1.0).abs() < 0.001);
        assert!((parsed.sliders[0].default - 0.3).abs() < 0.001);
    }

    #[test]
    fn test_parse_builtin_annotation() {
        let source = r#"
// @builtin time
// @builtin resolution
struct Params {
    resolution: vec2<f32>,
    time: f32,
    _pad: f32,
};
"#;
        let parsed = parse_shader_params(source);
        assert_eq!(parsed.builtins.len(), 2);
        assert_eq!(parsed.builtins[0].field_name, "time");
        assert_eq!(parsed.builtins[1].field_name, "resolution");
    }

    #[test]
    fn test_parse_struct_layout() {
        let source = r#"
struct CrtUniforms {
    resolution: vec2<f32>,
    curvature: f32,
    vignette: f32,
    time: f32,
    _pad: f32,
    _pad2: f32,
    _pad3: f32,
};
@group(0) @binding(3) var<uniform> params: CrtUniforms;
"#;
        let parsed = parse_shader_params(source);
        assert_eq!(parsed.fields.len(), 7);
        // vec2<f32> at offset 0 (8 bytes, align 8)
        assert_eq!(parsed.fields[0].name, "resolution");
        assert_eq!(parsed.fields[0].offset, 0);
        assert_eq!(parsed.fields[0].size, 8);
        // f32 at offset 8
        assert_eq!(parsed.fields[1].name, "curvature");
        assert_eq!(parsed.fields[1].offset, 8);
        // f32 at offset 12
        assert_eq!(parsed.fields[2].name, "vignette");
        assert_eq!(parsed.fields[2].offset, 12);
        // struct size rounded to 16-byte boundary
        assert_eq!(parsed.struct_size, 32);
    }

    #[test]
    fn test_build_uniform_bytes() {
        let source = r#"
// @slider curvature 0.0 1.0 0.3 "Curvature"
// @builtin time
struct Params {
    curvature: f32,
    time: f32,
    _pad0: f32,
    _pad1: f32,
};
"#;
        let parsed = parse_shader_params(source);
        let mut values = std::collections::HashMap::new();
        values.insert("curvature".to_string(), 0.75f32);
        let bytes = parsed.build_uniform_bytes(&values, 1.5, 0.0, [64.0, 64.0]);
        assert_eq!(bytes.len(), 16);
        // curvature at offset 0
        let v = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        assert!((v - 0.75).abs() < 0.001);
        // time at offset 4
        let t = f32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        assert!((t - 1.5).abs() < 0.001);
    }
}
