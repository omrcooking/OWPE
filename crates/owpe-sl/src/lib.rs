//! # `owpe-sl` (OWSL — OWPE Shader Language)
//!
//! Write a wallpaper shader **once** in `.owsl` and compile it through a minimal typed IR to:
//! - **HLSL SM 5.0** (DirectX 12 `siftx12` & DirectX 11)
//! - **GLSL 330 core** (OpenGL)
//! - **Vulkan GLSL 450** & **real binary SPIR-V** (Vulkan `siftvulkan`)

pub mod codegen;
pub mod ir;
pub mod lexer;

pub use ir::IrModule;

/// Shader stage for SPIR-V compilation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpirvStage {
    Vertex,
    Fragment,
}

/// Compiles Vulkan GLSL 450 source code into validated binary SPIR-V words (`Vec<u32>`).
pub fn glsl450_to_spirv(source: &str, stage: SpirvStage) -> Result<Vec<u32>, String> {
    let naga_stage = match stage {
        SpirvStage::Vertex => naga::ShaderStage::Vertex,
        SpirvStage::Fragment => naga::ShaderStage::Fragment,
    };
    let mut frontend = naga::front::glsl::Frontend::default();
    let options = naga::front::glsl::Options::from(naga_stage);
    let module = frontend
        .parse(&options, source)
        .map_err(|errs| format!("GLSL->SPIR-V parse error: {errs:?}"))?;

    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    );
    let info = validator
        .validate(&module)
        .map_err(|e| format!("GLSL->SPIR-V validation error: {e}"))?;

    let spv_opts = naga::back::spv::Options {
        lang_version: (1, 2),
        flags: naga::back::spv::WriterFlags::ADJUST_COORDINATE_SPACE,
        ..Default::default()
    };
    let pipeline_opts = naga::back::spv::PipelineOptions {
        shader_stage: naga_stage,
        entry_point: "main".to_string(),
    };

    naga::back::spv::write_vec(&module, &info, &spv_opts, Some(&pipeline_opts))
        .map_err(|e| format!("SPIR-V codegen error: {e}"))
}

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

/// Compiles `.owsl` source into all supported GPU backend languages (including real SPIR-V) in one pass.
pub fn compile_owsl(source: &str) -> Result<CompiledOwsl, String> {
    let ir = parse_owsl(source)?;
    let vulkan_glsl450 = codegen::emit_vulkan_glsl450(&ir);
    let spirv_words = glsl450_to_spirv(&vulkan_glsl450, SpirvStage::Fragment)?;
    Ok(CompiledOwsl {
        hlsl: codegen::emit_hlsl(&ir),
        glsl330: codegen::emit_glsl330(&ir),
        vulkan_glsl450,
        spirv_words,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_solar_pulse_to_all_targets_including_real_spirv() {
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
        let out = compile_owsl(src).expect("OWSL should compile to HLSL, GLSL, and real SPIR-V");
        assert!(out.hlsl.contains("lerp("));
        assert!(out.glsl330.contains("#version 330 core"));
        assert!(out.vulkan_glsl450.contains("#version 450"));
        assert_eq!(out.spirv_words[0], 0x0723_0203);
        assert!(out.spirv_words.len() > 80, "expected full SPIR-V shader");
    }
}
