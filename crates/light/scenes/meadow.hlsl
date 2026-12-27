#define CAM float3(0.0, 0.62, -3.2)
#define LOOK float3(0.7, 1.15, 6.0)
#define LENS 30.0
#define FSTOP 6.3
#define SUN float2(285.0, 17.0)
#define CLOUDS 0.35
#define HAZE 0.00012
#define TOP 420.0
#define FAR 7000.0

float land(float2 x) {
    float r = length(x), h = (fbm(x * 0.09, 3) - 0.5) * 1.5 + smoothstep(25.0, 260.0, r) * 14.0 * fbm(x * 0.011, 3);
    float far = smoothstep(300.0, 2200.0, r); if (far > 0.0) h += far * (330.0 * ridges(x * 0.0009 + 4.3, 5) + 60.0 * fbm(x * 0.004, 4));
    return h;
}
float2 map(float3 p) {
    float g = land(p.xz), y = p.y - g; float2 all = float2(y * 0.6, 1.0); float dist = length(p.xz - float2(0.0, -3.0));
    if (dist < 24.0 && y < 0.75) {
        float3 q = float3(p.x, y, p.z); float thin = smoothstep(0.35, 0.6, noise(p.xz * 0.8));
        add(all, grass(q, 0.019, 0.2 + 0.1 * thin, 0.0034, 1.0), 2.0); add(all, grass(float3(turn(q.xz, 0.6), q.y).xzy, 0.033, 0.34 + 0.12 * thin, 0.0036, 5.0), 3.0);
        float2 s = stones(q, 0.7, 0.12, 0.7); add(all, s.x, 4.0 + s.y);
    } else if (dist < 24.0) add(all, edge(y - 0.5), 2.0);
    // The old tree on the right.
    float3 t = p - float3(3.4, land(float2(3.4, 6.5)), 6.5); float b = length(t - float3(0.0, 2.6, 0.0)) - 3.3;
    if (b < 0.4) {
        float3 w = t; w.xz += (float2(noise(t.y * float2(1.3, 0.0)), noise(t.y * float2(1.1, 0.0) + 9.0)) - 0.5) * 0.35 * saturate(t.y);
        float d = limb(w, float3(0.0, -0.2, 0.0), float3(0.1, 1.7, 0.0), 0.2 + 0.12 * saturate(0.4 - t.y), 0.14); d = melt(d, limb(w, float3(0.1, 1.6, 0.0), float3(-0.9, 2.9, 0.3), 0.1, 0.03), 0.12); d = melt(d, limb(w, float3(0.1, 1.6, 0.0), float3(0.9, 3.2, -0.3), 0.11, 0.03), 0.12); d = melt(d, limb(w, float3(0.0, 1.2, 0.0), float3(0.3, 3.3, 0.9), 0.08, 0.02), 0.1);
        add(all, (d + (noise(t * float3(16.0, 3.0, 16.0)) - 0.5) * 0.035) * 0.7, 6.0);
        float c = ellipsoid(t - float3(-0.9, 3.3, 0.2), float3(1.15, 0.8, 1.0)); c = min(c, ellipsoid(t - float3(0.8, 3.6, -0.3), float3(1.2, 0.9, 1.1))); c = min(c, ellipsoid(t - float3(0.1, 4.3, 0.3), float3(1.1, 0.8, 1.0))); c = min(c, ellipsoid(t - float3(0.3, 2.9, 1.0), float3(1.0, 0.6, 0.8)));
        c += (fbm(t * 1.7, 3) - 0.5) * 0.9; add(all, leaves(t, c * 0.8, 0.075, 2.0), 7.0);
    } else add(all, edge(b), 7.0);
    // Firs at the edge of the meadow.
    if (dist > 14.0 && dist < 130.0 && y < 16.0) {
        float2 c = floor(p.xz / 6.0), h = hash2(c), m = (c + 0.5) * 6.0 + (h - 0.5) * 2.6; float2 e = 3.0 - abs(p.xz - (c + 0.5) * 6.0); float out_ = edge(min(e.x, e.y)) + 0.5;
        if (fbm(c * 0.21, 2) > 0.45 && m.y > 19.0) { float3 q = float3(p.x - m.x, p.y - land(m), p.z - m.y); add(all, min(fir(q, 7.0 + 7.0 * h.x, h.y * 50.0), out_), 8.0); } else add(all, out_, 8.0);
    } else if (dist <= 14.0) add(all, 16.0 - dist, 8.0); else if (dist < 130.0) add(all, y - 14.0, 8.0);
    return all;
}
Mat mat(float id, float3 p, float3 n) {
    float big = fbm(p.xz * 0.35, 3); Mat m = matte(float3(0.04, 0.045, 0.018), 0.95);
    if (id < 1.5) { float r = length(p.xz); if (r > 20.0) m.base = lerp(float3(0.06, 0.085, 0.022), float3(0.10, 0.10, 0.035), fbm(p.xz * 0.05, 4)); if (r > 350.0) { m.base = lerp(float3(0.022, 0.04, 0.018), float3(0.2, 0.19, 0.18) * (0.6 + 0.8 * fbm(p * 0.02, 4)), smoothstep(0.86, 0.68, n.y + 0.2 * (fbm(p.xz * 0.02, 4) - 0.5))); } }
    else if (id < 3.5) { float h = saturate((p.y - land(p.xz)) / 0.35); m = matte(lerp(float3(0.03, 0.055, 0.012), id < 2.5 ? float3(0.07, 0.115, 0.02) : float3(0.16, 0.15, 0.045), h * (0.6 + 0.6 * big)), 0.5); m.thin = 0.5; }
    else if (id < 5.5) { m = matte(lerp(float3(0.13, 0.12, 0.11), float3(0.32, 0.3, 0.27), frac(id) * 2.2) * (0.6 + 0.7 * fbm(p * 19.0, 3)), 0.85); m.base = lerp(m.base, float3(0.06, 0.08, 0.02), smoothstep(0.5, 0.7, noise(p * 6.0)) * saturate(n.y) * 0.7); }
    else if (id < 6.5) m = matte(float3(0.12, 0.09, 0.065) * (0.4 + 1.1 * fbm(p * float3(24.0, 5.0, 24.0), 3)), 0.9);
    else if (id < 7.5) { m = matte(lerp(float3(0.035, 0.07, 0.012), float3(0.11, 0.13, 0.025), hash(floor(p / 0.075))), 0.42); m.thin = 0.45; }
    else { m = matte(lerp(float3(0.012, 0.028, 0.014), float3(0.035, 0.06, 0.022), fbm(p * 1.3, 3)), 0.75); m.thin = 0.15; }
    return m;
}
