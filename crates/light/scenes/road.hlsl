#define CAM float3(-2.6, 1.55, -9.0)
#define LOOK float3(0.6, 1.2, 10.0)
#define LENS 28.0
#define FSTOP 8.0
#define SUN float2(-38.0, 5.0)
#define CLOUDS 0.45
#define TOP 420.0
#define FAR 9000.0
float land(float2 p) {
    float far = length(p), road = abs(p.x);
    float plain = (fbm(p * 0.05, 4) - 0.5) * 1.2 * smoothstep(5, 30, road) + (fbm(p * 1.3, 4) - 0.5) * 0.16 * smoothstep(3.6, 5.5, road) - 0.12 * smoothstep(3.7, 6.0, road);
    float hills = smoothstep(900, 3800, p.y + abs(p.x) * 0.5) * ridges(p * 0.00042 + 4.3, 8) * 520;
    return plain + hills;
}
float2 map(float3 p) {
    float2 all = float2(1e6, 0); float h = land(p.xz);
    add(all, (p.y - h) * 0.6, abs(p.x) < 3.7 ? 1 : 2);
    if (p.y < 0.5 && abs(p.x) > 3.4 && p.z < 60) { float2 c = floor(p.xz / 0.35), o = hash2(c) - 0.5; float r = 0.02 + 0.09 * pow(hash(c + 3.3), 6); float3 q = float3(p.x - (c.x + 0.5 + o.x * 0.5) * 0.35, p.y - h, p.z - (c.y + 0.5 + o.y * 0.5) * 0.35); add(all, (ellipsoid(q, float3(1, 0.7, 1.2) * r) + 0.02 * (noise(p * 30) - 0.5)) * 0.7, 3); }
    if (abs(p.x) > 4.5) { float2 c = floor(p.xz / 4.2), o = hash2(c + 9.1) - 0.5; if (hash(c + 5.5) > 0.35) { float s = 0.35 + 0.5 * hash(c + 1.2); float2 at = (c + 0.5 + o * 0.45) * 4.2; float3 q = p - float3(at.x, land(at) + s * 0.55, at.y); float d = ellipsoid(q, float3(s, s * 0.75, s)); if (d < 0.3) { float n = fbm(p * 9, 3); float tw = abs(noise(p * 34) - 0.5) + abs(noise(p.zxy * 31 + 5) - 0.5); d = max(d + (n - 0.5) * 0.35, (tw - 0.17) * 0.03); } add(all, d * 0.7, 4 + hash(c)); } }
    float pz = again(p.z, 45.0); float3 q = float3(p.x - 9.5, p.y, pz); add(all, limb(q, float3(0, 0, 0), float3(0, 8.6, 0), 0.15, 0.11), 6); add(all, box(q - float3(0, 7.9, 0), float3(1.15, 0.06, 0.05), 0.01), 6);
    return all;
}
Mat mat(float id, float3 p, float3 n) {
    if (id == 1) {
        float g = fbm(p.xz * 60, 3), big = fbm(p.xz * 0.9, 4); float3 c = lerp(0.055, 0.12, big) * float3(1.02, 1, 0.96) + (g - 0.5) * 0.07; float k = cells(p.xz * float2(0.55, 0.4) + fbm(p.xz * 2, 3) * 0.8).y; c *= lerp(0.35, 1, smoothstep(0.0, 0.03, k));
        float worn = smoothstep(0.38, 0.6, fbm(p.xz * 7, 4)); float mid = min(abs(p.x - 0.13), abs(p.x + 0.13)), edge = abs(abs(p.x) - 3.3); if (mid < 0.055) c = lerp(c, float3(0.62, 0.42, 0.08), worn * 0.85); if (edge < 0.055) c = lerp(c, 0.62, worn * 0.8);
        return matte(c, 0.72 - g * 0.15);
    }
    if (id == 2) { float a = fbm(p.xz * 0.35, 5), b = fbm(p.xz * 22, 3); float far = smoothstep(300, 1500, p.z); float3 c = lerp(float3(0.36, 0.26, 0.18), float3(0.52, 0.42, 0.31), a) * (0.72 + 0.5 * b); return matte(lerp(c, float3(0.27, 0.19, 0.15), far), 0.95); }
    if (id == 3) return matte(lerp(float3(0.25, 0.2, 0.16), float3(0.5, 0.42, 0.35), hash(floor(p.xz / 0.35))), 0.9);
    if (id >= 6) return matte(float3(0.16, 0.12, 0.09) * (0.7 + 0.6 * noise(p * float3(30, 2, 30))), 0.9);
    Mat m = matte(lerp(float3(0.20, 0.21, 0.12), float3(0.42, 0.36, 0.2), frac(id)) * (0.6 + 0.8 * noise(p * 40)), 0.9); m.thin = 0.35; return m;
}
