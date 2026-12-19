// LumenWall example shader: synthwave_grid.hlsl
// Retro sunset over an endless perspective grid. The sun breathes with the
// bass, the grid scrolls toward you, and holding the pointer sends a pulse
// wave down the floor. Move the mouse to lean the horizon.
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
    float2 look = (mp - 0.5) * onDisplay;

    float2 q = float2(p.x * aspect, p.y);
    float horizon = 0.42 + look.y * 0.03;

    // --- sky -----------------------------------------------------------------
    float skyGrad = saturate((p.y - horizon) / (1.0 - horizon));
    float3 col = lerp(float3(0.98, 0.45, 0.20), float3(0.35, 0.08, 0.55), smoothstep(0.0, 0.45, skyGrad));
    col = lerp(col, float3(0.05, 0.02, 0.16), smoothstep(0.4, 1.0, skyGrad));

    // stars fade in near the top
    float2 cell = floor(q * 180.0);
    float rnd = hash21(cell);
    float star = step(0.996, rnd) * smoothstep(0.55, 0.95, skyGrad);
    col += float3(0.9, 0.9, 1.0) * star * (0.5 + 0.5 * sin(t * 3.0 + rnd * 70.0));

    // --- striped sun ---------------------------------------------------------
    float2 sunC = float2(0.5 * aspect + look.x * 0.25, horizon + 0.10);
    float sunR = 0.21 * (1.0 + audio.x * 0.06);
    float sd = length(q - sunC);
    float inside = 1.0 - smoothstep(sunR - 0.004, sunR + 0.004, sd);
    // classic cut stripes, gaps grow toward the bottom of the disc
    float stripeBand = floor((q.y - (sunC.y - sunR)) * 26.0);
    float stripeCut = step((sunC.y - q.y) / sunR, 0.35)
                    * step(frac(stripeBand * 0.5 + t * 0.25), 0.18 + (sunC.y - q.y) / sunR * 0.35);
    float sunMask = inside * (1.0 - stripeCut);
    float3 sunCol = lerp(float3(1.0, 0.85, 0.25), float3(1.0, 0.25, 0.55), saturate((q.y - sunC.y) / sunR * 0.5 + 0.5));
    col = lerp(col, sunCol * (1.25 + audio.x * 0.5), sunMask);
    col += float3(1.0, 0.4, 0.6) * exp(-sd * sd * 30.0) * 0.45 * (1.0 + audio.x * 0.6);

    // --- perspective grid floor ----------------------------------------------
    if (p.y < horizon) {
        float depth = saturate((horizon - p.y) / horizon);
        float persp = 1.0 / (depth + 0.06);
        float2 guv = float2((p.x - 0.5) * persp * 1.4 + look.x * persp * 0.15,
                            persp * 0.55 - t * (0.35 + pressed * 0.4) + audio.w * 0.05);
        float2 grid = abs(frac(guv) - 0.5);
        float gridLine = 1.0 - smoothstep(0.0, 0.08, min(grid.x, grid.y));
        float fade = exp(-depth * 2.2);
        float3 floorCol = lerp(float3(0.05, 0.01, 0.12), float3(0.02, 0.0, 0.05), depth);
        // pulse wave races down the floor while the button is held
        float wave = pressed * exp(-abs(frac(depth * 1.6 - t * 0.8) - 0.0) * 6.0);
        float3 gridCol = float3(0.15, 0.85, 1.0) * (0.8 + audio.z * 0.7 + wave * 1.5);
        floorCol += gridCol * gridLine * fade;
        floorCol += float3(1.0, 0.35, 0.65) * exp(-depth * 5.0) * (0.25 + audio.x * 0.3);
        float horAA = smoothstep(horizon - 0.004, horizon + 0.004, p.y);
        col = lerp(floorCol, col, horAA);
    }

    // pointer glow
    float2 md2 = q - float2(mp.x * aspect, mp.y);
    col += float3(1.0, 0.5, 0.8) * exp(-dot(md2, md2) * 30.0) * (0.08 + onDisplay * 0.20 + pressed * 0.45);

    float2 vc = p - 0.5;
    col *= saturate(1.0 - dot(vc * float2(aspect * 0.6, 1.0), vc * float2(aspect * 0.6, 1.0)) * 0.5);
    float dither = (hash21(floor(uv * viewport.xy)) - 0.5) * (1.0 / 255.0);
    return float4(saturate(col + dither) * tint.rgb, 1.0);
}
