// What every scene can use. Metres, y is up. A scene brings: map, mat, and the camera and sun as defines.
cbuffer Frame : register(b0) { uint2 size; uint2 from; uint pass_; uint3 pad_; };
static uint seed_;
uint next_() { seed_ = seed_ * 747796405u + 2891336453u; uint w = ((seed_ >> ((seed_ >> 28u) + 4u)) ^ seed_) * 277803737u; return (w >> 22u) ^ w; }
// How exact the engine is at this place, in metres: anything nearer than this counts as touched.
static float fine_;
// The way to the border of a cell or of a bound, always large enough to be stepped over and never seen as a surface.
float edge(float d) { return max(d, 0) + fine_ * 1.7; }
float rnd() { return next_() * 2.3283064e-10; }

struct Mat {
    float3 base;   // colour, 0 to 1, as the material really is
    float rough;   // 0 mirror, 1 chalk
    float metal;   // 0 or 1
    float coat;    // clear lacquer or a wet film on top, 0 to 1
    float thin;    // light comes through from behind: leaf, paper, cloth
    float3 glow;   // shines by itself
};

// ---- noise
float hash1(float n) { return frac(sin(n) * 43758.5453); }
float hash(float2 p) { float3 q = frac(p.xyx * 0.1031); q += dot(q, q.yzx + 33.33); return frac((q.x + q.y) * q.z); }
float hash(float3 p) { p = frac(p * 0.1031); p += dot(p, p.zyx + 31.32); return frac((p.x + p.y) * p.z); }
float2 hash2(float2 p) { float3 q = frac(p.xyx * float3(0.1031, 0.1030, 0.0973)); q += dot(q, q.yzx + 33.33); return frac((q.xx + q.yz) * q.zy); }
float3 hash3(float3 p) { p = frac(p * float3(0.1031, 0.1030, 0.0973)); p += dot(p, p.yxz + 33.33); return frac((p.xxy + p.yxx) * p.zyx); }
// Random numbers come from a table: four at once, which is many times quicker than working them out.
Texture2D<float2> table_ : register(t0); SamplerState wrap_ : register(s0);
float noise(float2 p) { float2 i = floor(p), f = p - i; f = f * f * f * (f * (f * 6 - 15) + 10); float4 v = table_.GatherRed(wrap_, (i + 1) / 256.0); return lerp(lerp(v.w, v.z, f.x), lerp(v.x, v.y, f.x), f.y); }
float noise(float3 p) {
    float3 i = floor(p), f = p - i; f = f * f * (3 - 2 * f); float2 u = (i.xy + float2(37, 239) * i.z + 1) / 256.0;
    float4 v = lerp(table_.GatherRed(wrap_, u), table_.GatherGreen(wrap_, u), f.z); return lerp(lerp(v.w, v.z, f.x), lerp(v.x, v.y, f.x), f.y);
}
// Several sizes of noise on top of each other, 0 to 1. n = how many, 1 to 9.
float fbm(float2 p, int n) { float s = 0, a = 0.5, all = 0; [loop] for (int i = 0; i < n; i++) { s += a * noise(p); all += a; a *= 0.5; p = float2(1.6 * p.x + 1.2 * p.y, -1.2 * p.x + 1.6 * p.y) + 17.3; } return s / all; }
float fbm(float3 p, int n) { float s = 0, a = 0.5, all = 0; [loop] for (int i = 0; i < n; i++) { s += a * noise(p); all += a; a *= 0.5; p = p.yzx * 2.03 + 11.7; } return s / all; }
// Sharp mountain ridges, 0 to 1.
float ridges(float2 p, int n) { float s = 0, a = 0.5, all = 0, w = 1; [loop] for (int i = 0; i < n; i++) { float r = 1 - abs(noise(p) * 2 - 1); r *= r * w; w = saturate(r * 2); s += a * r; all += a; a *= 0.5; p = float2(1.6 * p.x + 1.2 * p.y, -1.2 * p.x + 1.6 * p.y) + 9.1; } return s / all; }
// x = way to the nearest seed, y = way to the border between cells, z = a number of this cell.
float3 cells(float2 p) {
    float2 i = floor(p), f = frac(p); float a = 9, b = 9, id = 0;
    [loop] for (int y = -1; y <= 1; y++) [loop] for (int x = -1; x <= 1; x++) { float2 g = float2(x, y); float2 r = g + hash2(i + g) - f; float d = dot(r, r); if (d < a) { b = a; a = d; id = hash(i + g + 7.7); } else if (d < b) b = d; }
    return float3(sqrt(a), sqrt(b) - sqrt(a), id);
}

// ---- shapes. Every one gives the way to its surface, below 0 inside.
float sphere(float3 p, float r) { return length(p) - r; }
float ellipsoid(float3 p, float3 r) { float k = length(p / r), g = length(p / (r * r)); return k * (k - 1) / max(g, 1e-6); }
float box(float3 p, float3 half_, float round_) { float3 q = abs(p) - half_ + round_; return length(max(q, 0)) + min(max(q.x, max(q.y, q.z)), 0) - round_; }
float box2(float2 p, float2 half_, float round_) { float2 q = abs(p) - half_ + round_; return length(max(q, 0)) + min(max(q.x, q.y), 0) - round_; }
float capsule(float3 p, float3 a, float3 b, float r) { float3 q = p - a, u = b - a; return length(q - u * saturate(dot(q, u) / dot(u, u))) - r; }
// Thick at a, thin at b.
float limb(float3 p, float3 a, float3 b, float ra, float rb) { float3 q = p - a, u = b - a; float h = saturate(dot(q, u) / dot(u, u)); return length(q - u * h) - lerp(ra, rb, h); }
float cylinder(float3 p, float r, float half_, float round_) { float2 q = float2(length(p.xz) - r, abs(p.y) - half_) + round_; return min(max(q.x, q.y), 0) + length(max(q, 0)) - round_; }
float cone(float3 p, float low, float high, float half_) { float h = saturate(p.y / (2 * half_) + 0.5); return max((length(p.xz) - lerp(low, high, h)) * 0.8, abs(p.y) - half_); }
float torus(float3 p, float R, float r) { return length(float2(length(p.xz) - R, p.y)) - r; }
// A flat outline d, made thick along the third axis z.
float thick(float d, float z, float half_) { float2 w = float2(d, abs(z) - half_); return min(max(w.x, w.y), 0) + length(max(w, 0)); }
// Two shapes flow into each other over k metres.
float melt(float a, float b, float k) { float h = max(k - abs(a - b), 0) / k; return min(a, b) - h * h * h * k / 6; }
float carve(float a, float hole, float k) { float h = max(k - abs(a + hole), 0) / k; return max(a, -hole) + h * h * h * k / 6; }
float2 turn(float2 p, float angle) { float s, c; sincos(angle, s, c); return float2(c * p.x - s * p.y, s * p.x + c * p.y); }
float again(float x, float every) { return x - every * round(x / every); }
void add(inout float2 all, float d, float id) { if (d < all.x) all = float2(d, id); }
Mat matte(float3 base, float rough) { Mat m; m.base = base; m.rough = rough; m.metal = 0; m.coat = 0; m.thin = 0; m.glow = 0; return m; }

// ---- growing things, ready to use. y = 0 is the ground there, so hand over p with the height of the ground taken off.
// Blades of grass or reeds: one in every cell of `size` metres, up to `high`, `wide` = width of a blade. They bend together.
float grass(float3 p, float size, float high, float wide, float seed) {
    if (p.y > high) return edge(p.y - high + size * 0.25);
    float up = saturate(p.y / high); p.xz += (float2(noise(p.xz * 1.1 + seed), noise(p.xz * 1.1 + seed + 41.7)) - 0.5) * min(high * 1.5, 0.45) * up * up;
    float2 b = floor(p.xz / size - 0.5); float d = edge(size * 0.3) / 0.6;
    [loop] for (int i = 0; i < 4; i++) {
        float2 c = b + float2(i & 1, i >> 1), h = hash2(c + seed), g = hash2(c + seed + 71.3); float tall = high * (0.25 + 0.75 * h.x * h.x), k = saturate(p.y / tall);
        float2 dir; sincos(h.y * 6.283, dir.x, dir.y); float2 q = p.xz - (c + 0.3 + 0.4 * g) * size - dir * (size * 0.6 * k * k); float w = wide * 0.5 * (1 - k * k * 0.95);
        float2 f = abs(float2(dot(q, dir), dot(q, float2(-dir.y, dir.x)))) - float2(w * 0.15, w); d = min(d, max(length(max(f, 0)) + min(max(f.x, f.y), 0), p.y - tall));
    }
    return d * 0.6;
}
// A fir or spruce of `high` metres with real branches. For 60 m and nearer; further away a jagged cone does.
float fir(float3 p, float high, float seed) {
    float l = length(p.xz), k = saturate(p.y / high), far = max(l - high * 0.24 * (1.1 - k), p.y - high * 1.02); if (far > high * 0.06) return edge(far - high * 0.03);
    float d = max(l - high * 0.014 * (1 - k) - 0.008, p.y - high * 0.99), a = atan2(p.z, p.x), gap = high * 0.034, n0 = floor(p.y / gap);
    [loop] for (int i = 0; i < 3; i++) {
        float n = n0 + i, h = (n + 0.5) * gap / high; if (h < 0.07 || h > 0.97) continue;
        float at = a + hash(float2(n, seed)) * 6.283, s = again(at, 0.8976); float2 r = hash2(float2(n + seed * 3.1, round(at / 0.8976) % 7)); float longest = high * (0.2 * pow(1 - h, 0.8) + 0.012) * (0.55 + 0.6 * r.x), u = l * cos(s), v = abs(l * sin(s)), t = saturate(u / longest);
        float w = p.y - h * high - (r.y - 0.5) * gap * 0.6 + u * 0.42 - u * t * 0.22 + v * 0.35, g = high * 0.011; float comb = (abs(frac((u - v * 0.8) / g + r.x) - 0.5) - 0.3) * g * 0.8;
        float e = max(max(abs(w) - high * 0.0045 * (1.15 - t) + (noise(p * (90 / high) + seed) - 0.5) * high * 0.016, v - longest * 0.3 * (1.05 - t) * saturate(t * 5)), max(u - longest, comb)); d = min(d, min(e, max(length(float2(w, v)) - high * 0.0025, u - longest * 0.9)));
    }
    return d * 0.5;
}
// Single leaves of `size` that fill a crown or bush. d = way to that body, best some ellipsoids melted together.
float leaves(float3 p, float d, float size, float seed) {
    if (d > size * 3) return edge(d - size * 1.5);
    float all = edge(size * 0.4) / 0.8; float body = d + (noise(p / size * 0.23 + seed) - 0.45) * size * 5;
    [loop] for (int i = 0; i < 2; i++) {
        float3 q = p; q.xz = turn(q.xz, 0.7 + i * 1.1 + seed); q.xy = turn(q.xy, 0.5 + i * 0.6); q = q / size + i * 0.5; float3 c = floor(q), h = hash3(c + seed + i * 17.0), e = 0.5 - abs(q - c - 0.5); q = q - c - 0.4 - 0.2 * h;
        q.xy = turn(q.xy, h.x * 6.283); q.yz = turn(q.yz, h.y * 6.283); float leaf = h.z < 0.2 ? 0.3 : ellipsoid(q, float3(0.46, 0.035, 0.22)); all = min(all, min(max(leaf * size * 0.6, body), edge((min(e.x, min(e.y, e.z)) + 0.09) * size) / 0.8));
    }
    return all * 0.8;
}
// Stones lying on the ground, one in every cell of `size`. Use it two or three times with other sizes. more = 0 to 1, how many lie there. y = a number of the stone, 0 to 0.45.
float2 stones(float3 p, float size, float more, float seed) {
    if (p.y > size * 0.6) return float2(edge(p.y - size * 0.5), 0);
    float2 x = turn(p.xz, seed) + (float2(noise(p.xz / size * 0.5), noise(p.xz / size * 0.5 + 19)) - 0.5) * size * 0.45, c = floor(x / size), h = hash2(c + seed * 13), q = x - (c + 0.5) * size - (h - 0.5) * size * 0.3; float2 e = size * 0.5 - abs(x - (c + 0.5) * size);
    float r = size * lerp(0.2, 0.55, hash(c + seed * 5)), out_ = edge(min(e.x, e.y)) + size * 0.12; if (hash(c + seed * 9) > more) return float2(out_, 0);
    float3 s = float3(q.x, p.y - r * 0.22, q.y); s.xz = turn(s.xz, h.x * 6.28); s.xy = turn(s.xy, (h.y - 0.5) * 0.7); float d = ellipsoid(s, float3(r, r * (0.26 + 0.26 * h.y), r * (0.55 + 0.4 * h.x))); if (d < size * 0.3) d += (noise(p * 2.2 / size + seed) - 0.5) * size * 0.13;
    return float2(min(d * 0.75, out_), hash(c + seed * 29) * 0.45);
}
// Fur or short hair on a body. d = way to the bare body, `high` = length of the hair in metres, comb = the way the hair lies: outwards plus along the body, length 1 to 3.
float fur(float3 p, float d, float3 comb, float high, float seed) {
    if (d > high * 1.3) return edge(d - high * 1.1);
    float3 q = p - comb * max(d, 0); float every = 0.0008 * exp2(ceil(log2(max(fine_ * 3 / 0.0008, 1)))); // single hairs lie flat on each other, only the tufts stand out
    float hair = noise(q / every + seed) + noise(q / every * 0.43 + 7.1), tuft = noise(q * (0.55 / high) + seed * 3), small = noise(q * (1.7 / high) + 3.3);
    return (d - high * (0.3 + 0.4 * tuft + 0.08 * small) - (hair - 1) * min(every * 1.6, high * 0.4)) * 0.5;
}
