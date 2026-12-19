// LumenWall example shader: nebula_drift.hlsl
// Deep-space nebula with domain-warped gas clouds, three parallax star layers
// that lean toward your pointer, and a bass-driven glow pulse.
// Contract: M7Uniforms cbuffer, fs_main entry (see assets/shaders/uniforms.wgsl).

cbuffer M7Uniforms : register(b0) {
    float4 viewport; // xy = pixels, z = seconds, w = aspect
    float4 tint;
    float4 audio;    // normalized bass / low-mid / high-mid / overall
    float4 geometry; // canvas scale for Fill/Fit/Stretch
    float4 mouse;    // xy = pointer uv, z = left button, w = pointer here
};

float hash21(float2 p) {
    return frac(sin(dot(p, float2(127.1, 311.7))) * 43758.5453);
}

float noise(float2 p) {
    float2 i = floor(p);
    float2 f = frac(p);
    float2 u = f * f * (3.0 - 2.0 * f);
    return lerp(lerp(hash21(i), hash21(i + float2(1, 0)), u.x),
                lerp(hash21(i + float2(0, 1)), hash21(i + float2(1, 1)), u.x), u.y);
}

float fbm(float2 p, int octaves) {
    float v = 0.0;
    float amp = 0.5;
    [loop]
    for (int i = 0; i < 5; i++) {
        if (i >= octaves) break;
        v += amp * noise(p);
        p = float2(p.x * 0.8 - p.y * 0.6, p.x * 0.6 + p.y * 0.8) * 2.03 + float2(1.7, 9.2);
        amp *= 0.52;
    }
    return v;
}

float starLayer(float2 p, float scale, float t, float seed) {
    float2 g = p * scale + seed;
    float2 id = floor(g);
    float rnd = hash21(id);
    float star = smoothstep(0.965, 1.0, rnd);
    float2 center = float2(hash21(id + 2.7), hash21(id + 9.3)) * 0.6 + 0.2;
    float d = length(frac(g) - center);
    float tw = 0.6 + 0.4 * sin(t * (1.0 + rnd * 3.0) + rnd * 80.0);
    return star * exp(-d * d * 26.0) * tw;
}

float4 fs_main(float2 uv : TEXCOORD0) : SV_Target {
    float t = viewport.z;
    float aspect = max(viewport.w, 0.001);
    float2 p = (uv - 0.5) * geometry.xy + 0.5;
    if (any(p < 0.0) || any(p > 1.0)) {
        return float4(0.0, 0.0, 0.0, 1.0);
    }
    float2 mp = (mouse.xy - 0.5) * geometry.xy + 0.5;
    float onDisplay = mouse.w;
    float pressed = mouse.z * onDisplay;
    float2 look = (mp - 0.5) * onDisplay; // parallax lean toward the pointer

    float2 q = float2(p.x * aspect, p.y);

    // domain-warped nebula, slowly churning
    float2 np = q * 1.8 + float2(t * 0.016, -t * 0.011);
    float warp1 = fbm(np + float2(0.0, t * 0.03), 4);
    float warp2 = fbm(np + float2(warp1 * 2.2 + 3.1, warp1 * 1.6 + 1.3) - float2(0.0, t * 0.02), 4);
    float cloud = fbm(np + 2.4 * float2(warp2, warp1), 4);

    float3 deepSpace = float3(0.012, 0.010, 0.030);
    float3 colA = float3(0.16, 0.05, 0.38); // violet
    float3 colB = float3(0.02, 0.30, 0.42); // teal
    float3 colC = float3(0.72, 0.16, 0.48); // magenta core
    float3 col = deepSpace;
    col = lerp(col, colA, smoothstep(0.25, 0.75, cloud));
    col = lerp(col, colB, smoothstep(0.35, 0.85, warp2) * smoothstep(0.7, 0.3, cloud));
    col += colC * pow(saturate(cloud), 3.0) * 0.9;

    // pointer gravity well bends the gas toward the cursor
    float2 md2 = q - float2(mp.x * aspect, mp.y);
    float md = length(md2);
    float well = pressed * exp(-md * md * 14.0);
    col += float3(0.45, 0.30, 0.85) * well * 0.35;

    // bass pulse breathes through the whole nebula
    float pulse = 1.0 + audio.x * 0.55 + audio.w * 0.2;
    col *= pulse;

    // three parallax star layers
    float stars = 0.0;
    stars += starLayer(q + look * 0.010, 55.0, t, 3.1) * 0.5;
    stars += starLayer(q + look * 0.028, 95.0, t, 7.7) * 0.85;
    stars += starLayer(q + look * 0.055, 170.0, t, 13.3) * 1.25;
    col += float3(0.90, 0.94, 1.0) * stars * (1.0 + audio.z * 0.5);
    col += float3(0.65, 0.75, 1.0) * starLayer(q + look * 0.04, 260.0, t, 21.9) * 0.5;

    // occasional shooting star: one per ~9 s slot, diagonal streak
    float slot = floor(t / 9.0);
    float phase = frac(t / 9.0);
    float hasStar = step(0.45, frac(slot * 0.618));
    float2 head = float2(frac(slot * 0.37) * 0.7 + 0.15, 0.95 - frac(slot * 0.53) * 0.25);
    float2 tail = head + float2(-0.28, 0.16);
    float2 hp = head - float2(phase * 0.85, -phase * 0.45);
    float along = saturate(dot(q - tail, hp - tail) / max(dot(hp - tail, hp - tail), 1e-5));
    float2 closest = tail + (hp - tail) * along;
    float streak = (1.0 - smoothstep(0.0, 0.006, length(q - closest))) * hasStar
                 * smoothstep(0.0, 0.15, phase) * (1.0 - smoothstep(0.55, 0.8, phase));
    col += float3(0.9, 0.95, 1.0) * streak * (1.0 - along * 0.7) * 1.5;

    // soft cursor halo so the pointer feels like a light source
    col += float3(0.35, 0.30, 0.65) * exp(-md * md * 22.0) * (0.10 + onDisplay * 0.25 + pressed * 0.5);

    float2 vc = p - 0.5;
    col *= saturate(1.0 - dot(vc, vc) * 0.7);
    float dither = (hash21(floor(uv * viewport.xy)) - 0.5) * (1.0 / 255.0);
    return float4(saturate(col + dither) * tint.rgb, 1.0);
}
