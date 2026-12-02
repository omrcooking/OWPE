// Custom DX12 HLSL Pixel Shader for OWPE (.owpe addon)
// FrameParams (u_time, u_width, u_height, u_addon0..u_addon3) and VSOut are pre-included.
float4 ps_addon(VSOut input) : SV_Target {
    float2 aspect = float2(u_width / max(u_height, 1.0), 1.0);
    float2 p = (input.uv - 0.5) * aspect;
    float r = length(p);
    float a = atan2(p.y, p.x);

    float3 bg = float3(0.086, 0.086, 0.078);
    float3 fg = float3(0.902, 0.886, 0.847);
    float3 accent = float3(0.851, 0.263, 0.149);

    float rings = 10.0 + u_addon2 * 14.0;
    float wave = sin(r * rings * 6.28318 - u_time * 1.8 + sin(a * 3.0 + u_addon1) * 0.35);
    float lineMask = 1.0 - smoothstep(0.0, 0.14, abs(wave));

    float core = exp(-r * 3.2) * u_addon0;
    float3 col = bg;
    col = lerp(col, fg, lineMask * 0.35);
    col = lerp(col, accent, saturate(core * 0.75 + lineMask * core * 0.5));
    return float4(col, 1.0);
}
