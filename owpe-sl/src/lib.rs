//! # `owpe-sl` (OWSL — OWPE Shader Language)
//!
//! Write a wallpaper shader **once** in `.owsl` and compile it through a minimal typed IR to:
//! - **HLSL SM 5.0** (DirectX 12 `siftx12` & DirectX 11)
//! - **GLSL 330 core** (OpenGL)
//! - **Vulkan GLSL 450** & **SPIR-V binary** (Vulkan)

pub mod codegen;
pub mod ir;
pub mod lexer;

pub use ir::IrModule;

/// Compiled multi-backend shader outputs generated from a single `.owsl` source file.
#[derive(Debug, Clone)]
pub struct CompiledOwsl {
    pub hlsl: String,
    pub glsl330: String,
    pub vulkan_glsl450: String,
    pub spirv_words: Vec<u32>,
}

/// Parses `.owsl` source into the OWSL Intermediate Representation (`IrModule`).
pub fn parse_owsl(source: &str) -> Result<IrModule, String> {
    let tokens = lexer::tokenize(source)?;
    let mut parser = ir::Parser::new(tokens);
    parser.parse_module()
}

/// Compiles `.owsl` source into all supported GPU backend languages in one pass.
pub fn compile_owsl(source: &str) -> Result<CompiledOwsl, String> {
    let ir = parse_owsl(source)?;
    Ok(CompiledOwsl {
        hlsl: codegen::emit_hlsl(&ir),
        glsl330: codegen::emit_glsl330(&ir),
        vulkan_glsl450: codegen::emit_vulkan_glsl450(&ir),
        spirv_words: codegen::emit_spirv_stub(&ir),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_solar_pulse_to_all_targets() {
        let src = r#"
            fn shade(uv: vec2) -> vec4 {
                let aspect = vec2(res.x / max(res.y, 1.0), 1.0);
                let p = (uv - vec2(0.5, 0.5)) * aspect;
                let r = length(p);
                let a = atan2(p.y, p.x);
                let wave = sin(r * 12.0 - time * 1.8 + sin(a * 3.0 + addon1) * 0.35);
                let col = mix(vec3(0.1, 0.1, 0.1), vec3(0.85, 0.26, 0.15), clamp(abs(wave), 0.0, 1.0));
                return vec4(col.x, col.y, col.z, 1.0);
            }
        "#;
        let out = compile_owsl(src).expect("OWSL should compile cleanly");
        assert!(out.hlsl.contains("lerp("));
        assert!(out.hlsl.contains("float4 ps_addon(VSOut input) : SV_Target"));
        assert!(out.glsl330.contains("#version 330 core"));
        assert!(out.glsl330.contains("atan(p.y, p.x)"));
        assert!(out.vulkan_glsl450.contains("#version 450"));
        assert!(out.vulkan_glsl450.contains("push_constant"));
        assert_eq!(out.spirv_words[0], 0x0723_0203);
    }
}
