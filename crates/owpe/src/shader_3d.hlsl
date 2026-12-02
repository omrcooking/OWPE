cbuffer Scene3D : register(b0) {
    float4x4 u_mvp;
    float4x4 u_model;
    float4   u_cam_pos;   // xyz = camera world pos, w = time
    float4   u_base_col;  // rgb = material base, a = wire/grid factor
    float4   u_rim_col;   // rgb = accent rim, a = specular strength
    float4   u_bg_col;    // rgb = studio background, a = 1.0 for floor quad else 0.0
    float4   u_pad0;
    float4   u_pad1;
};

struct VSIn {
    float3 pos    : POSITION;
    float3 normal : NORMAL;
};

struct VSOut {
    float4 clip_pos  : SV_Position;
    float3 world_pos : TEXCOORD0;
    float3 world_nrm : TEXCOORD1;
};

VSOut vs_3d(VSIn input) {
    VSOut o;
    float4 wp = mul(u_model, float4(input.pos, 1.0));
    o.clip_pos  = mul(u_mvp, float4(input.pos, 1.0));
    o.world_pos = wp.xyz;
    o.world_nrm = normalize(mul((float3x3)u_model, input.normal));
    return o;
}

float4 ps_3d(VSOut input, bool front_face : SV_IsFrontFace) : SV_Target {
    // Anti-aliased infinite architectural 3D floor grid
    if (u_bg_col.a > 0.5) {
        float2 p = input.world_pos.xz * 2.2;
        float2 grid = abs(frac(p - 0.5) - 0.5) / max(fwidth(p), 0.0005);
        float line_alpha = 1.0 - min(min(grid.x, grid.y), 1.0);
        float dist = length(input.world_pos.xz);
        float fade = exp(-dist * dist * 0.14);
        // Subtle contact shadow under the floating 3D object
        float shadow = exp(-dist * dist * 1.4) * 0.35;
        float3 col = u_bg_col.rgb * (1.0 - shadow);
        col = lerp(col, lerp(u_bg_col.rgb, u_base_col.rgb, 0.32), line_alpha * fade * 0.65);
        return float4(col, 1.0);
    }

    float3 N = normalize(input.world_nrm);
    if (!front_face) {
        N = -N;
    }
    float3 V = normalize(u_cam_pos.xyz - input.world_pos);

    // 3-point studio lighting
    float3 L_key  = normalize(float3(0.55, 0.78, 0.52));
    float3 L_fill = normalize(float3(-0.65, 0.25, 0.35));
    float3 L_rim  = normalize(float3(-0.45, 0.55, -0.75));

    float diff_key  = max(dot(N, L_key), 0.0);
    float diff_fill = max(dot(N, L_fill), 0.0) * 0.26;
    float hemi      = 0.16 + 0.18 * (N.y * 0.5 + 0.5);

    // Crisp Blinn-Phong studio specular
    float3 H_key = normalize(L_key + V);
    float spec   = pow(max(dot(N, H_key), 0.0), 42.0) * (0.48 + 0.25 * u_rim_col.a);

    // Fresnel accent rim light
    float ndotv   = saturate(dot(N, V));
    float fresnel = pow(1.0 - ndotv, 3.2);
    float rim     = fresnel * (0.35 + 0.65 * max(dot(N, L_rim), 0.0));

    float3 col = u_base_col.rgb * (hemi + diff_key * 0.84 + diff_fill)
               + u_rim_col.rgb * rim * 0.92
               + float3(1.0, 0.98, 0.95) * spec;

    // Subtle elevation contour sheen when density slider > 0.75
    if (u_base_col.a > 0.01) {
        float band = abs(frac(input.world_pos.y * 12.0 - u_cam_pos.w * 0.35) - 0.5);
        float fw = max(fwidth(input.world_pos.y * 12.0), 0.001);
        float iso = 1.0 - smoothstep(0.0, fw * 1.4, band);
        col = lerp(col, u_rim_col.rgb, iso * u_base_col.a * 0.75);
    }

    // Gentle tone mapping
    col = col / (col + float3(0.18, 0.18, 0.18)) * 1.15;
    return float4(saturate(col), 1.0);
}
