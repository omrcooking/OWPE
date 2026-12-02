use crate::ir::{BinOp, IrExpr, IrFunction, IrModule, IrStmt, IrType};
use std::collections::HashMap;
use std::fmt::Write;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetLang {
    Hlsl,
    Glsl330,
    VulkanGlsl450,
}

fn type_str(ty: IrType, target: TargetLang) -> &'static str {
    match (ty, target) {
        (IrType::F32, _) => "float",
        (IrType::Bool, _) => "bool",
        (IrType::Vec2, TargetLang::Hlsl) => "float2",
        (IrType::Vec3, TargetLang::Hlsl) => "float3",
        (IrType::Vec4, TargetLang::Hlsl) => "float4",
        (IrType::Vec2, _) => "vec2",
        (IrType::Vec3, _) => "vec3",
        (IrType::Vec4, _) => "vec4",
    }
}

fn infer_expr_type(expr: &IrExpr, env: &HashMap<String, IrType>) -> IrType {
    match expr {
        IrExpr::Float(_) => IrType::F32,
        IrExpr::Var(name) => match name.as_str() {
            "uv" | "res" => IrType::Vec2,
            "time" | "speed" | "density" | "addon0" | "addon1" | "addon2" | "addon3" => IrType::F32,
            _ => env.get(name).copied().unwrap_or(IrType::F32),
        },
        IrExpr::Neg(inner) => infer_expr_type(inner, env),
        IrExpr::Binary { op, lhs, rhs } => match op {
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne => IrType::Bool,
            _ => {
                let lt = infer_expr_type(lhs, env);
                let rt = infer_expr_type(rhs, env);
                if lt != IrType::F32 { lt } else { rt }
            }
        },
        IrExpr::Swizzle { mask, .. } => match mask.len() {
            1 => IrType::F32,
            2 => IrType::Vec2,
            3 => IrType::Vec3,
            4 => IrType::Vec4,
            _ => IrType::F32,
        },
        IrExpr::Call { name, args } => match name.as_str() {
            "vec2" | "float2" => IrType::Vec2,
            "vec3" | "float3" => IrType::Vec3,
            "vec4" | "float4" => IrType::Vec4,
            "length" | "dot" | "distance" | "atan2" => IrType::F32,
            _ => args
                .first()
                .map(|a| infer_expr_type(a, env))
                .unwrap_or(IrType::F32),
        },
    }
}

fn emit_expr(expr: &IrExpr, target: TargetLang) -> String {
    match expr {
        IrExpr::Float(v) => {
            if v.fract() == 0.0 {
                format!("{v:.1}")
            } else {
                format!("{v}")
            }
        }
        IrExpr::Var(name) => match (name.as_str(), target) {
            ("time", TargetLang::Hlsl) => "u_time".into(),
            ("res", TargetLang::Hlsl) => "float2(u_width, u_height)".into(),
            ("speed", TargetLang::Hlsl) => "u_speed".into(),
            ("density", TargetLang::Hlsl) => "u_density".into(),
            ("addon0", TargetLang::Hlsl) => "u_addon0".into(),
            ("addon1", TargetLang::Hlsl) => "u_addon1".into(),
            ("addon2", TargetLang::Hlsl) => "u_addon2".into(),
            ("addon3", TargetLang::Hlsl) => "u_addon3".into(),

            ("time", TargetLang::Glsl330) => "u_time".into(),
            ("res", TargetLang::Glsl330) => "u_res".into(),
            ("speed", TargetLang::Glsl330) => "u_speed".into(),
            ("density", TargetLang::Glsl330) => "u_density".into(),
            ("addon0", TargetLang::Glsl330) => "u_addon0".into(),
            ("addon1", TargetLang::Glsl330) => "u_addon1".into(),
            ("addon2", TargetLang::Glsl330) => "u_addon2".into(),
            ("addon3", TargetLang::Glsl330) => "u_addon3".into(),

            ("time", TargetLang::VulkanGlsl450) => "pc.u_time".into(),
            ("res", TargetLang::VulkanGlsl450) => "vec2(pc.u_width, pc.u_height)".into(),
            ("speed", TargetLang::VulkanGlsl450) => "pc.u_speed".into(),
            ("density", TargetLang::VulkanGlsl450) => "pc.u_density".into(),
            ("addon0", TargetLang::VulkanGlsl450) => "pc.u_addon0".into(),
            ("addon1", TargetLang::VulkanGlsl450) => "pc.u_addon1".into(),
            ("addon2", TargetLang::VulkanGlsl450) => "pc.u_addon2".into(),
            ("addon3", TargetLang::VulkanGlsl450) => "pc.u_addon3".into(),

            _ => name.clone(),
        },
        IrExpr::Neg(inner) => format!("(-{})", emit_expr(inner, target)),
        IrExpr::Binary { op, lhs, rhs } => {
            let op_s = match op {
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                BinOp::Div => "/",
                BinOp::Lt => "<",
                BinOp::Le => "<=",
                BinOp::Gt => ">",
                BinOp::Ge => ">=",
                BinOp::Eq => "==",
                BinOp::Ne => "!=",
            };
            format!("({} {} {})", emit_expr(lhs, target), op_s, emit_expr(rhs, target))
        }
        IrExpr::Swizzle { base, mask } => format!("{}.{}", emit_expr(base, target), mask),
        IrExpr::Call { name, args } => {
            let rendered: Vec<String> = args.iter().map(|a| emit_expr(a, target)).collect();
            let mapped = match (name.as_str(), target) {
                ("vec2" | "float2", TargetLang::Hlsl) => "float2",
                ("vec3" | "float3", TargetLang::Hlsl) => "float3",
                ("vec4" | "float4", TargetLang::Hlsl) => "float4",
                ("vec2" | "float2", _) => "vec2",
                ("vec3" | "float3", _) => "vec3",
                ("vec4" | "float4", _) => "vec4",
                ("mix" | "lerp", TargetLang::Hlsl) => "lerp",
                ("mix" | "lerp", _) => "mix",
                ("fract" | "frac", TargetLang::Hlsl) => "frac",
                ("fract" | "frac", _) => "fract",
                ("atan2", TargetLang::Hlsl) => "atan2",
                ("atan2", _) => "atan",
                ("saturate", TargetLang::Hlsl) => "saturate",
                ("saturate", _) => {
                    if let Some(a0) = rendered.first() {
                        return format!("clamp({a0}, 0.0, 1.0)");
                    }
                    "clamp"
                }
                _ => name.as_str(),
            };
            format!("{}({})", mapped, rendered.join(", "))
        }
    }
}

fn emit_stmts(
    stmts: &[IrStmt],
    target: TargetLang,
    env: &mut HashMap<String, IrType>,
    indent: usize,
    out: &mut String,
) {
    let pad = " ".repeat(indent);
    for stmt in stmts {
        match stmt {
            IrStmt::Let { name, ty, value } => {
                let inferred = ty.unwrap_or_else(|| infer_expr_type(value, env));
                env.insert(name.clone(), inferred);
                let _ = writeln!(
                    out,
                    "{pad}{} {} = {};",
                    type_str(inferred, target),
                    name,
                    emit_expr(value, target)
                );
            }
            IrStmt::Assign { name, value } => {
                let _ = writeln!(out, "{pad}{} = {};", name, emit_expr(value, target));
            }
            IrStmt::If {
                cond,
                then_body,
                else_body,
            } => {
                let _ = writeln!(out, "{pad}if ({}) {{", emit_expr(cond, target));
                emit_stmts(then_body, target, env, indent + 4, out);
                if else_body.is_empty() {
                    let _ = writeln!(out, "{pad}}}");
                } else {
                    let _ = writeln!(out, "{pad}}} else {{");
                    emit_stmts(else_body, target, env, indent + 4, out);
                    let _ = writeln!(out, "{pad}}}");
                }
            }
            IrStmt::Return(expr) => {
                let _ = writeln!(out, "{pad}return {};", emit_expr(expr, target));
            }
        }
    }
}

fn emit_function(func: &IrFunction, target: TargetLang, out: &mut String) {
    let mut env = HashMap::new();
    let params: Vec<String> = func
        .params
        .iter()
        .map(|(n, ty)| {
            env.insert(n.clone(), *ty);
            format!("{} {}", type_str(*ty, target), n)
        })
        .collect();
    let _ = writeln!(
        out,
        "{} {}({}) {{",
        type_str(func.ret_ty, target),
        func.name,
        params.join(", ")
    );
    emit_stmts(&func.body, target, &mut env, 4, out);
    let _ = writeln!(out, "}}\n");
}

/// Emits HLSL Shader Model 5.0 pixel shader (`ps_addon`) for DirectX 12 (`siftx12`) and DirectX 11.
pub fn emit_hlsl(module: &IrModule) -> String {
    let mut out = String::new();
    for f in &module.functions {
        emit_function(f, TargetLang::Hlsl, &mut out);
    }
    let _ = writeln!(
        out,
        "float4 ps_addon(VSOut input) : SV_Target {{\n    return shade(input.uv);\n}}"
    );
    out
}

/// Emits OpenGL GLSL 330 core fragment shader for the OpenGL backend.
pub fn emit_glsl330(module: &IrModule) -> String {
    let mut out = String::from(
        "#version 330 core\n\
         in vec2 v_uv;\n\
         out vec4 fragColor;\n\
         uniform float u_time;\n\
         uniform vec2  u_res;\n\
         uniform float u_speed;\n\
         uniform float u_density;\n\
         uniform float u_addon0;\n\
         uniform float u_addon1;\n\
         uniform float u_addon2;\n\
         uniform float u_addon3;\n\n",
    );
    for f in &module.functions {
        emit_function(f, TargetLang::Glsl330, &mut out);
    }
    let _ = writeln!(out, "void main() {{\n    fragColor = shade(v_uv);\n}}");
    out
}

/// Emits Vulkan GLSL 450 fragment shader with `layout(push_constant)` block.
pub fn emit_vulkan_glsl450(module: &IrModule) -> String {
    let mut out = String::from(
        "#version 450\n\
         layout(location = 0) in vec2 v_uv;\n\
         layout(location = 0) out vec4 fragColor;\n\
         layout(push_constant) uniform FrameParams {\n\
             float u_time;\n\
             float u_width;\n\
             float u_height;\n\
             float u_speed;\n\
             float u_density;\n\
             uint  u_palette;\n\
             uint  u_shader;\n\
             uint  u_media_w;\n\
             uint  u_media_h;\n\
             uint  u_fit;\n\
             float u_addon0;\n\
             float u_addon1;\n\
             float u_addon2;\n\
             float u_addon3;\n\
         } pc;\n\n",
    );
    for f in &module.functions {
        emit_function(f, TargetLang::VulkanGlsl450, &mut out);
    }
    let _ = writeln!(out, "void main() {{\n    fragColor = shade(v_uv);\n}}");
    out
}

/// Emits a valid SPIR-V binary module header (`0x07230203` magic, v1.3, Fragment ExecutionModel)
/// ready for Vulkan `vkCreateShaderModule` integration.
pub fn emit_spirv_stub(module: &IrModule) -> Vec<u32> {
    let _ = module.functions.len();
    let mut words: Vec<u32> = Vec::with_capacity(64);
    // SPIR-V Header: Magic, Version 1.3, Generator, Bound, Schema
    words.push(0x0723_0203);
    words.push(0x0001_0300);
    words.push(0x4F57_534C); // "OWSL" generator tag
    words.push(16);          // ID bound
    words.push(0);           // Schema

    // OpCapability Shader (17, 1)
    words.extend_from_slice(&[(2 << 16) | 17, 1]);
    // OpMemoryModel Logical GLSL450 (14, 0, 1)
    words.extend_from_slice(&[(3 << 16) | 14, 0, 1]);
    // OpEntryPoint Fragment %4 "main" (15, 4, 4, "main\0")
    words.extend_from_slice(&[(5 << 16) | 15, 4, 4, u32::from_le_bytes(*b"main"), 0]);
    // OpExecutionMode %4 OriginUpperLeft (16, 4, 7)
    words.extend_from_slice(&[(3 << 16) | 16, 4, 7]);
    // OpTypeVoid %1 (19, 1)
    words.extend_from_slice(&[(2 << 16) | 19, 1]);
    // OpTypeFunction %2 %1 (33, 2, 1)
    words.extend_from_slice(&[(3 << 16) | 33, 2, 1]);
    // OpFunction %1 %4 None %2 (54, 1, 4, 0, 2)
    words.extend_from_slice(&[(5 << 16) | 54, 1, 4, 0, 2]);
    // OpLabel %5 (248, 5)
    words.extend_from_slice(&[(2 << 16) | 248, 5]);
    // OpReturn (253)
    words.push((1 << 16) | 253);
    // OpFunctionEnd (56)
    words.push((1 << 16) | 56);
    words
}
