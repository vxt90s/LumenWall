// LumenWall example shader: anime_multiverse.hlsl
// Night ocean under a ringed moon. Your cursor carries a swirling chakra orb;
// hold the left button to charge a rasengan-style energy ball with shockwave
// rings, and fire wisps orbit the pointer while it is on the display.
// Contract: M7Uniforms cbuffer, fs_main entry (see assets/shaders/uniforms.wgsl).

cbuffer M7Uniforms : register(b0) {
    float4 viewport; // xy = pixels, z = seconds, w = aspect
    float4 tint;
    float4 audio;    // normalized bass / low-mid / high-mid / overall
    float4 geometry; // canvas scale for Fill/Fit/Stretch
    float4 mouse;    // xy = pointer uv, z = left button, w = pointer here
};

float hash21(float2 p) {
    float3 p3 = frac(float3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return frac((p3.x + p3.y) * p3.z);
}

float noise(float2 p) {
    float2 i = floor(p);
    float2 f = frac(p);
    float2 u = f * f * (3.0 - 2.0 * f);
    return lerp(lerp(hash21(i), hash21(i + float2(1, 0)), u.x),
                lerp(hash21(i + float2(0, 1)), hash21(i + float2(1, 1)), u.x), u.y);
}

float fbm(float2 p) {
    float v = 0.0;
    float amp = 0.5;
    [unroll]
    for (int i = 0; i < 3; i++) {
        v += amp * noise(p);
        p = float2(p.x * 0.8 - p.y * 0.6, p.x * 0.6 + p.y * 0.8) * 2.07 + float2(1.3, 7.1);
        amp *= 0.5;
    }
    return v;
}

float3 fireRamp(float temp) {
    temp = saturate(temp);
    float3 c = lerp(float3(0.35, 0.03, 0.00), float3(0.95, 0.35, 0.03), smoothstep(0.05, 0.45, temp));
    c = lerp(c, float3(1.0, 0.75, 0.25), smoothstep(0.45, 0.8, temp));
    return lerp(c, float3(1.0, 0.97, 0.88), smoothstep(0.8, 1.0, temp));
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
    float2 pd = float2((p.x - mp.x) * aspect, p.y - mp.y);
    float md = length(pd);

    // While held, the orb pulls the scene toward the cursor (gravity lens).
    float2 sp = p;
    float lens = pressed * smoothstep(0.55, 0.0, md);
    sp += normalize(pd + 1e-5) * lens * lens * 0.05;

    // --- night sky + ocean -------------------------------------------------
    float horizon = 0.36;
    float2 q = float2(sp.x * aspect, sp.y);
    float skyGrad = saturate((sp.y - horizon) / 0.64);
    float3 col = lerp(float3(0.11, 0.14, 0.18), float3(0.045, 0.06, 0.10), smoothstep(0.0, 0.4, skyGrad));
    col = lerp(col, float3(0.015, 0.02, 0.04), smoothstep(0.3, 1.0, skyGrad));

    // ringed moon, upper left
    float2 moonPos = float2(-0.30, 0.78);
    float mDist = length(q - moonPos);
    float rings = abs(sin(mDist * 46.0));
    float ringLine = (1.0 - smoothstep(0.0, 0.10, rings)) * (1.0 - smoothstep(0.03, 0.22, mDist));
    col += float3(0.30, 0.20, 0.50) * ringLine * 0.8;
    col += float3(0.85, 0.88, 1.0) * (1.0 - smoothstep(0.045, 0.06, mDist)) * 0.9;
    col += float3(0.35, 0.38, 0.55) * exp(-mDist * 6.0) * 0.5;

    // twinkling stars
    float2 cell = floor(q * 160.0);
    float starRnd = hash21(cell);
    float star = step(0.997, starRnd) * smoothstep(0.35, 0.8, skyGrad);
    col += float3(0.8, 0.85, 1.0) * star * (0.5 + 0.5 * sin(t * 2.0 + starRnd * 60.0));

    if (sp.y < horizon) {
        float depth = saturate((horizon - sp.y) / 0.36);
        float persp = 1.0 / (depth + 0.08);
        float2 wuv = float2(sp.x * persp * 1.4, persp * 2.2 + t * 0.55);
        float w1 = noise(wuv * float2(1.5, 3.0));
        float w2 = noise(wuv * float2(3.2, 6.5) - float2(t * 0.3, 0.0));
        float3 water = lerp(float3(0.05, 0.08, 0.12), float3(0.01, 0.02, 0.04), depth);
        float crest = smoothstep(0.62, 0.85, w1 * 0.65 + w2 * 0.35) * (1.0 - depth * 0.8);
        water += float3(0.30, 0.38, 0.50) * crest * 0.7;
        // moonlight glitter path
        float glit = smoothstep(0.75, 0.98, noise(float2(sp.x * 90.0, persp * 6.0 - t * 1.5)));
        water += float3(0.45, 0.5, 0.65) * glit * exp(-abs(sp.x - 0.20) * 5.0) * (1.0 - depth);
        float horAA = smoothstep(horizon - 0.004, horizon + 0.004, sp.y);
        col = lerp(water, col, horAA);
    }

    // drifting mist over the horizon
    float mist = fbm(float2(q.x * 1.6 + t * 0.03, sp.y * 5.0));
    col += float3(0.10, 0.13, 0.18) * mist * smoothstep(0.25, 0.55, skyGrad) * (1.0 - skyGrad) * 0.5;

    // --- cursor chakra orb ---------------------------------------------------
    float bass = audio.x;
    float orbPulse = 0.85 + 0.30 * sin(t * 6.0) + bass * 0.8;
    float orbR = lerp(0.030, 0.085, pressed) * orbPulse;
    if (onDisplay > 0.5) {
        float ang = atan2(pd.y, pd.x);
        float spiral = abs(sin(ang * 3.0 + md * 60.0 - t * (6.0 + pressed * 22.0)));
        float filaments = smoothstep(0.55, 0.95, spiral);
        float orbCore = smoothstep(orbR, orbR * 0.25, md);
        float orbGlow = exp(-md * md / max(orbR * orbR * 2.2, 1e-5));
        float3 orbCol = lerp(float3(0.15, 0.5, 1.0), float3(0.7, 0.95, 1.0), filaments);
        col += orbCol * orbGlow * (0.35 + pressed * 0.9);
        col = lerp(col, orbCol * 1.2 + float3(0.9, 0.9, 0.9), orbCore * (0.35 + pressed * 0.55) * filaments);
        col += float3(0.9, 0.98, 1.0) * exp(-md * md * 900.0) * (0.4 + pressed * 1.2);

        // expanding shockwave rings while held
        float ringPhase = frac(t * 0.9 - md * 2.4);
        float ring = (1.0 - smoothstep(0.0, 0.03, abs(md - ringPhase * 0.4))) * pressed;
        col += float3(0.55, 0.85, 1.0) * ring * (1.0 - ringPhase) * 1.2;

        // fire wisps orbiting the pointer
        [unroll]
        for (int i = 0; i < 5; i++) {
            float fi = float(i);
            float speed = 2.2 + fi * 0.7;
            float radius = 0.035 + 0.016 * frac(fi * 0.37);
            float a = t * speed + fi * 1.2566;
            float2 wispPos = float2(cos(a) * radius * aspect, sin(a * 1.3) * radius) + pd;
            float wd = length(wispPos);
            float wob = noise(float2(ang * 2.0 + t * 3.0, md * 30.0 - t * 4.0));
            float flame = exp(-wd * wd * 1400.0) * (0.6 + 0.4 * wob);
            col += fireRamp(0.35 + 0.65 * exp(-wd * 18.0)) * flame * (0.8 + pressed * 0.9);
        }
    }

    // vignette, exposure, dither
    float2 vc = sp - 0.5;
    col *= saturate(1.0 - dot(vc * float2(aspect, 1.0), vc * float2(aspect, 1.0)) * 0.55);
    col = (col * (2.51 * col + 0.03)) / (col * (2.43 * col + 0.59) + 0.14);
    float dither = (hash21(floor(uv * viewport.xy)) - 0.5) * (1.0 / 255.0);
    return float4(saturate(col + dither) * tint.rgb, 1.0);
}
