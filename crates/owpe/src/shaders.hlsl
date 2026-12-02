cbuffer FrameParams : register(b0) {
    float u_time;
    float u_width;
    float u_height;
    float u_speed;
    float u_density;
    uint  u_palette;
    uint  u_shader;
    uint  u_media_w;
    uint  u_media_h;
    uint  u_fit;
    float u_addon0;
    float u_addon1;
    float u_addon2;
    float u_addon3;
    uint  u_pad0;
    uint  u_pad1;
};

StructuredBuffer<uint> MediaPixels : register(t0);

struct VSOut {
    float4 pos : SV_Position;
    float2 uv  : TEXCOORD0;
};

VSOut vs_main(uint vid : SV_VertexID) {
    VSOut o;
    float2 p = float2((vid == 1) ? 3.0 : -1.0, (vid == 2) ? 3.0 : -1.0);
    o.pos = float4(p, 0.0, 1.0);
    o.uv  = float2(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return o;
}

void get_palette(uint idx, out float3 bg, out float3 fg, out float3 muted, out float3 accent) {
    if (idx == 1) { // paper
        bg     = float3(0.949, 0.937, 0.910);
        fg     = float3(0.106, 0.102, 0.094);
        muted  = float3(0.812, 0.788, 0.737);
        accent = float3(0.851, 0.263, 0.149);
    } else if (idx == 2) { // slate
        bg     = float3(0.078, 0.098, 0.122);
        fg     = float3(0.863, 0.890, 0.918);
        muted  = float3(0.165, 0.212, 0.259);
        accent = float3(0.878, 0.478, 0.247);
    } else if (idx == 3) { // amber
        bg     = float3(0.071, 0.067, 0.055);
        fg     = float3(0.941, 0.706, 0.294);
        muted  = float3(0.200, 0.173, 0.118);
        accent = float3(0.910, 0.416, 0.173);
    } else if (idx == 4) { // moss
        bg     = float3(0.082, 0.102, 0.086);
        fg     = float3(0.847, 0.878, 0.835);
        muted  = float3(0.169, 0.212, 0.180);
        accent = float3(0.788, 0.416, 0.231);
    } else { // charcoal
        bg     = float3(0.086, 0.086, 0.078);
        fg     = float3(0.902, 0.886, 0.847);
        muted  = float3(0.239, 0.231, 0.212);
        accent = float3(0.851, 0.263, 0.149);
    }
}

float hash21(float2 p) {
    int2 ip = (int2)floor(p + 0.5);
    uint n = (uint)(ip.x * 374761393 + ip.y * 668265263);
    n = (n ^ (n >> 13)) * 1274126177u;
    n = n ^ (n >> 16);
    return (float)(n & 0x00FFFFFFu) / 16777216.0;
}

float noise2(float2 p) {
    float2 i = floor(p);
    float2 f = p - i;
    float2 u = f * f * (3.0 - 2.0 * f);
    float a = hash21(i);
    float b = hash21(i + float2(1.0, 0.0));
    float c = hash21(i + float2(0.0, 1.0));
    float d = hash21(i + float2(1.0, 1.0));
    return lerp(lerp(a, b, u.x), lerp(c, d, u.x), u.y);
}

float fbm(float2 p, float t) {
    float v = 0.0;
    float amp = 0.55;
    float freq = 1.0;
    for (int i = 0; i < 4; i++) {
        v += amp * noise2(p * freq + float2(t * 0.12 * (i + 1), -t * 0.08 * (i + 1)));
        freq *= 2.03;
        amp *= 0.48;
    }
    return v;
}

// 0: Topographic Field 04
float3 shader_topo(float2 uv, float2 px, float t, float3 bg, float3 fg, float3 muted, float3 accent) {
    float3 col = bg;
    // Survey registration grid
    float2 g = abs(frac(px / 96.0 - 0.5) - 0.5) * 96.0;
    float gridLine = 1.0 - smoothstep(0.0, 1.2, min(g.x, g.y));
    col = lerp(col, muted, gridLine * 0.22);

    float levels = 7.0 + u_density * 10.0;
    float h = fbm(px * 0.0026, t) * levels;
    float f = abs(frac(h - 0.5) - 0.5);
    float fw = max(fwidth(h), 0.001);
    float lineMask = 1.0 - smoothstep(0.0, fw * 1.45, f);

    float major = abs(frac(h / 3.0 - 0.5) - 0.5);
    float majorMask = 1.0 - smoothstep(0.0, max(fwidth(h / 3.0), 0.001) * 1.8, major);

    col = lerp(col, fg, lineMask * 0.34);
    col = lerp(col, accent, majorMask * 0.88);
    return col;
}

// 1: Architectural Sun Study
float3 shader_sun(float2 uv, float2 px, float t, float3 bg, float3 fg, float3 muted, float3 accent) {
    float3 col = bg;
    float2 aspect = float2(u_width / max(u_height, 1.0), 1.0);
    float2 p = (uv - 0.5) * aspect;

    float ang = -0.35 + sin(t * 0.18) * 0.22;
    float cs = cos(ang), sn = sin(ang);
    float2 rp = float2(p.x * cs - p.y * sn, p.x * sn + p.y * cs);

    float slats = 6.0 + u_density * 10.0;
    float band = frac(rp.y * slats + t * 0.06);
    float louver = smoothstep(0.02, 0.06, band) * (1.0 - smoothstep(0.42, 0.46, band));
    col = lerp(col, fg, louver * 0.10);

    // Drafting frame border
    float m = 0.075;
    float2 dFrame = abs(uv - 0.5) - (0.5 - m);
    float frameDist = abs(max(dFrame.x, dFrame.y));
    float frameLine = 1.0 - smoothstep(0.0, 0.002, frameDist);
    col = lerp(col, muted, frameLine * 0.6);

    // Solar azimuth dial
    float2 dialC = float2(0.22 * aspect.x, 0.02);
    float rad = 0.26;
    float dRing = abs(length(p - dialC) - rad);
    col = lerp(col, muted, (1.0 - smoothstep(0.0, 0.0025, dRing)) * 0.7);

    float sunA = t * 0.25;
    float2 sunP = dialC + float2(cos(sunA), sin(sunA)) * rad;
    float dSun = length(p - sunP);
    col = lerp(col, accent, 1.0 - smoothstep(0.009, 0.013, dSun));

    // Radial arm
    float2 ba = sunP - dialC;
    float2 pa = p - dialC;
    float proj = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-5), 0.0, 1.0);
    float dArm = length(pa - ba * proj);
    col = lerp(col, accent, (1.0 - smoothstep(0.0, 0.002, dArm)) * 0.8);
    return col;
}

// 2: Braun CRT Oscilloscope
float3 shader_oscilloscope(float2 uv, float2 px, float t, float3 bg, float3 fg, float3 muted, float3 accent) {
    float3 col = bg;
    float2 g = abs(frac(uv * float2(10.0, 8.0) - 0.5) - 0.5);
    float graticule = 1.0 - smoothstep(0.0, 0.012, min(g.x, g.y));
    col = lerp(col, muted, graticule * 0.35);

    // Primary carrier wave
    float freq = 3.0 + u_density * 5.0;
    float waveY = 0.5 + sin(uv.x * 6.28318 * freq + t * 1.9) * 0.14 * cos(uv.x * 6.28318 * 1.5 - t * 0.55);
    float dWave = abs(uv.y - waveY);
    float trace = exp(-dWave * 210.0) + exp(-dWave * 45.0) * 0.25;
    col = lerp(col, fg, saturate(trace));

    // Secondary harmonic
    float waveY2 = 0.5 + cos(uv.x * 6.28318 * (freq * 0.5 + 1.0) - t * 1.3) * 0.09 * sin(uv.x * 6.28318 * 2.0 + t * 0.7);
    float dWave2 = abs(uv.y - waveY2);
    float trace2 = exp(-dWave2 * 240.0) + exp(-dWave2 * 60.0) * 0.2;
    col = lerp(col, accent, saturate(trace2) * 0.85);
    return col;
}

// 3: Rain on Drafting Glass
float3 shader_rain(float2 uv, float2 px, float t, float3 bg, float3 fg, float3 muted, float3 accent) {
    float3 col = bg;
    // Dusk horizon band
    if (uv.y > 0.64) {
        col = lerp(col, muted, 0.20);
    }
    float horizon = 1.0 - smoothstep(0.0, 0.002, abs(uv.y - 0.64));
    col = lerp(col, muted, horizon * 0.5);

    float cols = 22.0 + u_density * 38.0;
    float2 st = uv * float2(cols, cols * 0.18);
    float colId = floor(st.x);
    float speed = 0.45 + hash21(float2(colId, 3.1)) * 0.9;
    float yShift = st.y - t * speed - hash21(float2(colId, 7.7)) * 10.0;
    float cellY = floor(yShift);
    float2 f = float2(frac(st.x) - 0.5, frac(yShift));

    float jitter = (hash21(float2(colId, cellY)) - 0.5) * 0.55;
    float dx = f.x - jitter;

    // Raindrop head
    float dDrop = length(float2(dx * 1.4, (f.y - 0.85) * 5.0));
    float dropMask = 1.0 - smoothstep(0.08, 0.16, dDrop);

    // Rain streak tail
    float tailMask = (1.0 - smoothstep(0.0, 0.045, abs(dx))) * smoothstep(0.15, 0.85, f.y) * step(f.y, 0.86);

    bool isAccent = hash21(float2(colId, cellY + 19.0)) > 0.84;
    col = lerp(col, fg, tailMask * 0.28);
    col = lerp(col, isAccent ? accent : fg, dropMask * (isAccent ? 0.85 : 0.6));
    return col;
}

// 4: Celestial Vernier Orrery
float3 shader_orrery(float2 uv, float2 px, float t, float3 bg, float3 fg, float3 muted, float3 accent) {
    float3 col = bg;
    float2 aspect = float2(u_width / max(u_height, 1.0), 1.0);
    float2 p = (uv - 0.5) * aspect;
    float r = length(p);
    float a = atan2(p.y, p.x);

    // Outer vernier ticks
    float maxR = 0.41;
    if (r >= maxR && r <= maxR + 0.022) {
        float deg = frac((a / 6.28318 + 0.5) * 72.0);
        float tick = 1.0 - smoothstep(0.0, 0.08, abs(deg - 0.5));
        col = lerp(col, muted, tick * 0.55);
    }

    // Center pivot
    col = lerp(col, accent, 1.0 - smoothstep(0.008, 0.011, r));

    int rings = 4 + (int)(u_density * 4.0);
    for (int i = 1; i <= 8; i++) {
        if (i > rings) break;
        float ri = (maxR * (float)i) / (float)rings;
        float dRing = abs(r - ri);
        col = lerp(col, muted, (1.0 - smoothstep(0.0, 0.0018, dRing)) * 0.65);

        float ang = t * (0.65 / ((float)i * 0.55 + 0.4)) + (float)i * 1.4;
        float2 bp = float2(cos(ang), sin(ang)) * ri;
        float dBody = length(p - bp);
        float3 bCol = (i == rings) ? accent : fg;
        col = lerp(col, bCol, 1.0 - smoothstep(0.006, 0.009, dBody));
    }
    return col;
}

// 5: Swiss Vector Field
float3 shader_kinetic(float2 uv, float2 px, float t, float3 bg, float3 fg, float3 muted, float3 accent) {
    float3 col = bg;
    float spacing = max(24.0, 56.0 - u_density * 26.0);
    float2 cell = floor(px / spacing);
    float2 center = (cell + 0.5) * spacing;
    float2 local = px - center;

    float2 n = center / float2(max(u_width, 1.0), max(u_height, 1.0));
    float angle = sin(n.x * 5.2 + t * 0.8) * cos(n.y * 4.1 - t * 0.6) * 3.14159;
    float2 dir = float2(cos(angle), sin(angle));

    float halfLen = spacing * 0.38;
    float proj = clamp(dot(local, dir), -halfLen, halfLen);
    float dist = length(local - dir * proj);

    float emph = abs(sin(angle));
    float width = (emph > 0.92) ? 1.5 : 1.0;
    float needle = 1.0 - smoothstep(width * 0.4, width * 1.1, dist);
    float3 nCol = (emph > 0.92) ? accent : fg;
    float alpha = (emph > 0.92) ? 0.92 : (0.35 + emph * 0.35);
    return lerp(col, nCol, needle * alpha);
}

float4 ps_shader(VSOut input) : SV_Target {
    float3 bg, fg, muted, accent;
    get_palette(u_palette, bg, fg, muted, accent);
    float2 px = input.pos.xy;
    float t = u_time;

    float3 col;
    if (u_shader == 1)      col = shader_sun(input.uv, px, t, bg, fg, muted, accent);
    else if (u_shader == 2) col = shader_oscilloscope(input.uv, px, t, bg, fg, muted, accent);
    else if (u_shader == 3) col = shader_rain(input.uv, px, t, bg, fg, muted, accent);
    else if (u_shader == 4) col = shader_orrery(input.uv, px, t, bg, fg, muted, accent);
    else if (u_shader == 5) col = shader_kinetic(input.uv, px, t, bg, fg, muted, accent);
    else                    col = shader_topo(input.uv, px, t, bg, fg, muted, accent);

    return float4(col, 1.0);
}

float4 unpack_rgba(uint packed) {
    return float4(
        (float)(packed & 0xFF) / 255.0,
        (float)((packed >> 8) & 0xFF) / 255.0,
        (float)((packed >> 16) & 0xFF) / 255.0,
        (float)((packed >> 24) & 0xFF) / 255.0
    );
}

float4 ps_media(VSOut input) : SV_Target {
    if (u_media_w == 0 || u_media_h == 0) {
        return float4(0.086, 0.086, 0.078, 1.0);
    }

    float2 uv = input.uv;
    float screenAspect = u_width / max(u_height, 1.0);
    float mediaAspect = (float)u_media_w / max((float)u_media_h, 1.0);

    if (u_fit == 0) { // Cover
        if (screenAspect > mediaAspect) {
            float scale = mediaAspect / screenAspect;
            uv.y = (uv.y - 0.5) * scale + 0.5;
        } else {
            float scale = screenAspect / mediaAspect;
            uv.x = (uv.x - 0.5) * scale + 0.5;
        }
    } else if (u_fit == 1) { // Contain
        if (screenAspect > mediaAspect) {
            float scale = screenAspect / mediaAspect;
            uv.x = (uv.x - 0.5) * scale + 0.5;
        } else {
            float scale = mediaAspect / screenAspect;
            uv.y = (uv.y - 0.5) * scale + 0.5;
        }
        if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
            return float4(0.086, 0.086, 0.078, 1.0);
        }
    }

    // Bilinear sample from RGBA8 StructuredBuffer<uint>
    float fx = saturate(uv.x) * (float)(u_media_w - 1);
    float fy = saturate(uv.y) * (float)(u_media_h - 1);
    uint x0 = (uint)floor(fx);
    uint y0 = (uint)floor(fy);
    uint x1 = min(x0 + 1, u_media_w - 1);
    uint y1 = min(y0 + 1, u_media_h - 1);
    float tx = frac(fx);
    float ty = frac(fy);

    float4 c00 = unpack_rgba(MediaPixels[y0 * u_media_w + x0]);
    float4 c10 = unpack_rgba(MediaPixels[y0 * u_media_w + x1]);
    float4 c01 = unpack_rgba(MediaPixels[y1 * u_media_w + x0]);
    float4 c11 = unpack_rgba(MediaPixels[y1 * u_media_w + x1]);

    return lerp(lerp(c00, c10, tx), lerp(c01, c11, tx), ty);
}
