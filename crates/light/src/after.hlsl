// The light. A path of light is followed from the eye through the scene, in one loop with one call of map.
#ifndef LENS
#define LENS 35.0
#endif
#ifndef FSTOP
#define FSTOP 8.0
#endif
#ifndef HAZE
#define HAZE 0.00003
#endif
#ifndef SUN
#define SUN float2(40.0, 30.0)
#endif
#ifndef FAR
#define FAR 20000.0
#endif
#ifndef FOCUS
#define FOCUS LOOK
#endif
#ifndef CLOUDS
#define CLOUDS 0.0
#endif
RWStructuredBuffer<float4> sum_ : register(u0);
RWStructuredBuffer<float4> skin_ : register(u1);
RWStructuredBuffer<float4> way_ : register(u2);
RWStructuredBuffer<float4> dome_ : register(u3);
static const uint DW = 512, DH = 256;
static const float PI = 3.14159265;

float3 sun_way() { float2 a = float2(SUN) * PI / 180; return normalize(float3(sin(a.x) * cos(a.y), sin(a.y), cos(a.x) * cos(a.y))); }

// Sunlight through real air: small molecules make it blue, dust makes it white and warm.
static const float3 AIR = float3(5.8e-6, 13.5e-6, 33.1e-6); static const float DUST = 9e-6; static const float3 OZONE = float3(0.65e-6, 1.88e-6, 0.085e-6);
static const float RE = 6371e3, RA = 6471e3;
float out_of(float3 o, float3 d, float r) { float b = dot(o, d), c = dot(o, o) - r * r, h = b * b - c; return h < 0 ? -1 : -b + sqrt(h); }
float3 thick_air(float3 o, float3 d) {
    float b = dot(o, d), h = b * b - dot(o, o) + RE * RE; if (h > 0 && b < 0) return 1e9;
    float s = out_of(o, d, RA) / 12; float3 all = 0;
    [loop] for (int i = 0; i < 12; i++) { float y = length(o + d * s * (i + 0.5)) - RE; all += (AIR * exp(-y / 8000) + DUST * 1.1 * exp(-y / 1200) + OZONE * max(0, 1 - abs(y - 25000) / 15000)) * s; }
    return all;
}
float3 air_light(float3 d) {
    float3 s = sun_way(), o = float3(0, RE + 300, 0); d.y = max(d.y, 0.002); d = normalize(d);
    float far = out_of(o, d, RA), mu = dot(d, s); float3 through = 0, r = 0, m = 0; float before = 0;
    float pr = 3 / (16 * PI) * (1 + mu * mu), g = 0.78, pm = 3 / (8 * PI) * (1 - g * g) * (1 + mu * mu) / ((2 + g * g) * pow(1 + g * g - 2 * g * mu, 1.5));
    [loop] for (int i = 1; i <= 40; i++) {
        float e = far * pow(i / 40.0, 2), step = e - before; float3 p = o + d * (before + step * 0.5); before = e; float y = length(p) - RE;
        float hr = exp(-y / 8000) * step, hm = exp(-y / 1200) * step; through += AIR * hr + DUST * 1.1 * hm + OZONE * max(0, 1 - abs(y - 25000) / 15000) * step;
        float3 a = exp(-(through + thick_air(p, s))); r += a * hr; m += a * hm;
    }
    // The second and later scatterings, roughly: they fill the sky with soft light after sunset.
    float low = saturate(s.y * 4 + 0.6); float3 more = float3(0.10, 0.17, 0.34) * 0.05 * low * low * (0.6 + 0.4 * exp(-d.y * 3));
    // Light that was scattered more than once comes from everywhere. With it the sky lights the ground as measured on clear days (0.2 of the sun at 45 degrees, 0.4 at 17).
    more += (r * AIR + m * DUST) / (4 * PI) * float3(0.9, 1.25, 1.8) / 0.12;
    return 20 * (r * AIR * pr + m * DUST * pm + more * 0.12) + float3(0.6, 0.8, 1.3) * 1e-5;
}
[numthreads(8, 8, 1)] void Dome(uint3 id : SV_DispatchThreadID) {
    if (id.x >= DW || id.y >= DH) return;
    float v = (id.y + 0.5) / DH, y = v * v, a = (id.x + 0.5) / DW * 2 * PI, f = sqrt(saturate(1 - y * y)); dome_[id.y * DW + id.x] = float4(air_light(float3(sin(a) * f, y, cos(a) * f)), 1);
}
float3 dome(float3 d) {
    float u = frac(atan2(d.x, d.z) / (2 * PI) + 1) * DW - 0.5, v = clamp(sqrt(max(d.y, 0)) * DH - 0.5, 0, DH - 1.001); int x = (int)floor(u), y = (int)v; float2 f = float2(u - x, v - y);
    uint a = (x + DW) % DW, b = (x + 1 + DW) % DW; return lerp(lerp(dome_[y * DW + a].rgb, dome_[y * DW + b].rgb, f.x), lerp(dome_[(y + 1) * DW + a].rgb, dome_[(y + 1) * DW + b].rgb, f.x), f.y);
}
float3 sun_light() { return 20 * exp(-thick_air(float3(0, RE + 300, 0), sun_way())); }
#ifndef OWN_SKY
float3 own_sky(float3 d, float3 air) { return air; }
#endif
float3 sky(float3 d) {
    float3 c = dome(d);
    if (CLOUDS > 0 && d.y > 0.015) {
        float2 q = d.xz / (d.y + 0.09); float n = fbm(q * 0.9 + 3.1, 7), more = fbm(q * 0.9 + 3.1 + sun_way().xz * 0.12, 5); float dense = smoothstep(1 - CLOUDS * 0.75, 1.25 - CLOUDS * 0.6, n + 0.18 * (fbm(q * 5, 4) - 0.5));
        float lit = saturate(0.55 + (n - more) * 4); float3 s = dome_[DW * 150].rgb; float3 cloud = (dome(normalize(float3(d.x, 0.5, d.z))) * 1.6 + dome(normalize(sun_way() * float3(1, 0, 1) + float3(0, 0.12, 0))) * 0.9 * lit + s * 0.0);
        c = lerp(c, cloud, dense * smoothstep(0.015, 0.16, d.y) * 0.95);
    }
    return own_sky(d, c);
}

void frame_of(float3 n, out float3 a, out float3 b) { float s = n.z >= 0 ? 1 : -1, k = -1 / (s + n.z), m = n.x * n.y * k; a = float3(1 + s * n.x * n.x * k, s * m, -s * n.x); b = float3(m, s + n.y * n.y * k, -n.y); }
float3 cosine(float3 n) { float u = rnd() * 2 * PI, z = rnd(); float3 a, b; frame_of(n, a, b); float r = sqrt(z); return normalize(a * (r * cos(u)) + b * (r * sin(u)) + n * sqrt(1 - z)); }
// A small mirror of a rough surface, only those that can be seen from here.
float3 facet(float3 n, float3 v, float rough) {
    float a = max(rough * rough, 0.0008); float3 x, y; frame_of(n, x, y); float3 w = float3(dot(v, x), dot(v, y), dot(v, n)); float3 h = normalize(float3(a * w.x, a * w.y, max(w.z, 1e-3)));
    float u = rnd() * 2 * PI, z = (1 - rnd()) * (1 + h.z) - h.z, s = sqrt(saturate(1 - z * z)); float3 c = float3(s * cos(u), s * sin(u), z) + h; c = normalize(float3(a * c.x, a * c.y, max(c.z, 1e-4))); return x * c.x + y * c.y + n * c.z;
}
float fresnel(float c, float f0) { return f0 + (1 - f0) * pow(saturate(1 - c), 5); }
float shine(float3 n, float3 v, float3 l, float rough) { float3 h = normalize(v + l); float a = max(rough * rough, 0.0008), a2 = a * a, nh = saturate(dot(n, h)), nl = saturate(dot(n, l)), nv = max(dot(n, v), 1e-3), d = nh * nh * (a2 - 1) + 1; float g = 0.5 / max(nl * sqrt(nv * nv * (1 - a2) + a2) + nv * sqrt(nl * nl * (1 - a2) + a2), 1e-5); return a2 / (PI * d * d) * g * nl; }

[numthreads(8, 8, 1)] void Light(uint3 id : SV_DispatchThreadID) {
    uint2 at = from + id.xy; if (at.x >= size.x || at.y >= size.y) return;
    uint slot = at.y * size.x + at.x; seed_ = slot * 9781u + pass_ * 6271u + 1u; next_(); seed_ ^= pass_ * 26699u; next_();
    // The camera: a real lens on a full-frame body. One ray a round: more state in the loop made the chip ten times slower.
    float3 eye = CAM, look = normalize(LOOK - eye), right = normalize(cross(float3(0, 1, 0), look)), up = cross(look, right);
    float grain = 36.0 / LENS / size.x, spread = grain, focus = dot(FOCUS - eye, look), open = LENS / FSTOP * 0.0005;
    float2 j = float2(rnd(), rnd()); float2 s = (at + 0.5 + (float2(rnd(), rnd()) + j - 1) * 0.75 - size * 0.5) / size.x * 36.0 / LENS; float3 rd = normalize(look + right * s.x - up * s.y);
    float u0 = rnd() * 2 * PI, q0 = sqrt(rnd()) * open; float3 sharp = eye + rd * (focus / dot(rd, look)), ro = eye + right * (q0 * cos(u0)) + up * (q0 * sin(u0)); rd = normalize(sharp - ro);
    float3 sun = sun_way(), sunny = sun_light(), all = 0, through = 1, wait = 0, next_o = 0, next_d = 0, next_t = 0, first = 1, side = -rd, n = 0; float t = 0.01, first_t = 0, who = 0, e = 0;
    bool shadow = false, mirror = true, guide = true, over = false; int bounce = 0, feel = -1, long_ = 0, brushed = 0; float fog = 0;
    [loop] for (int i = 0; i < STEPS; i++) {
        // One call of map for everything: on the way, and four times around a point to feel which way the surface looks.
        float3 p = ro + rd * t, o4 = 0; if (feel >= 0) { o4 = 0.5773 * (2 * float3((((feel + 3) >> 1) & 1), ((feel >> 1) & 1), (feel & 1)) - 1); }
        float eps = max(0.0002, t * spread * 0.4) * (1 + pow(max(long_ - 380, 0) * 0.02, 3)); fine_ = eps; float2 m = map(p + o4 * e); // a ray that skims along the ground settles there in the end
        if (feel >= 0) { n += o4 * m.x; if (++feel < 4) continue; }
        else {
        bool gone = t > FAR || (p.y > TOP && rd.y > 0);
        // In a corner the light begins a little inside the next wall. The first steps set it free, or corners get black dots.
        bool leaves_ = bounce > 0 && long_ < 3 && m.x <= eps;
        if ((m.x > eps || leaves_) && !gone) {
            float far_ = leaves_ ? eps : m.x * PACE;
#ifdef MIST
            // Spray, fog, steam: light meets single drops there. Whether it does on this step is drawn by lot, which is exact on average.
            float4 ball = MIST; float to = length(p - ball.xyz) - ball.w; if (to > 0) far_ = min(far_, to + ball.w * 0.02);
            else {
                far_ = min(far_, ball.w * 0.05); float lot = -log(max(rnd(), 1e-6)), much = mist(p + rd * far_ * rnd()) * far_;
                if (lot < much) {
                    if (shadow) { wait *= 0.35; if (max(wait.r, wait.g) < 0.02) wait = 0; }
                    else {
                        if (guide) { first = 1; side = -rd; first_t = t; fog = 1; } guide = false; mirror = false; bounce++; float mu = dot(rd, sun), k = 1.36 - 1.2 * mu * 0.8;
                        wait = through * sunny * (0.7 * (1 - 0.36) / (4 * PI * pow(max(k, 0.05), 1.5)) + 0.3 / (4 * PI)); next_o = p; float z = rnd() * 2 - 1, a_ = rnd() * 2 * PI, r_ = sqrt(1 - z * z); next_d = normalize(float3(r_ * cos(a_), z, r_ * sin(a_)) + rd * 0.7);
                        next_t = through; spread = grain * 12; shadow = true; ro = p; rd = sun; t = 0; long_ = 0; continue;
                    }
                }
            }
#endif
            t += far_; long_++; continue;
        }
        if (shadow) {
            if (gone) all += min(wait, 30);
            shadow = false; if (bounce >= BOUNCES) { over = true; break; } ro = next_o; rd = next_d; through = next_t; t = 0; long_ = 0; continue;
        }
        float air = 1 - exp(-t * HAZE * (gone ? 0 : 1));
        if (gone) {
            float3 c = sky(rd); float disc = dot(rd, sun); if (mirror && disc > 0.99998 && rd.y > 0) c += sunny * 3000; all += min(through * c, guide ? 1e5 : 25); if (guide) { first = 1; side = -rd; first_t = FAR; } over = true; break;
        }
        if (air > 0.001) { all += through * dome(normalize(float3(rd.x, max(rd.y, 0.02), rd.z))) * air; through *= 1 - air; }
        who = m.y; feel = 0; n = 0; e = max(eps * 0.7, 0.0004); continue;
        }
        feel = -1; n = normalize(n + 1e-9);
        // It only brushes past an edge: go on. Counted as a hit it would leave black dots along every edge.
        if (dot(n, rd) > -0.04 && brushed < 10) { brushed++; t += eps * 2; continue; }
        if (dot(n, rd) > 0) n = normalize(n - 1.02 * rd * dot(n, rd));
        Mat a = mat(who, p, n); a.base = saturate(a.base); a.rough = clamp(a.rough, 0.03, 1); float3 v = -rd; float nv = saturate(dot(n, v));
        if (guide) { first = lerp(a.base, 1, 0.0) + 0.02; side = n; first_t = t; }
        all += min(through * a.glow, guide ? 1e5 : 25);
        // The coat on top, then metal or a plain body with a thin shine.
        float coat = a.coat * fresnel(nv, 0.04), body = a.metal > 0.5 ? 1 : 0.04 * (1 - a.rough * 0.5) + max(0.96 - a.rough, 0) * pow(1 - nv, 5); // soil and grass have no mirror at flat angles
        float3 o = p + n * eps * 2.5; float pick = rnd(); float3 nd, nt = through; bool glassy = false; wait = 0; float nl = dot(n, sun);
        if (pick < coat) { nd = reflect(rd, n); glassy = true; }
        else {
            float3 tint = a.metal > 0.5 ? a.base : 1; if (nl > 0) wait += (1 - coat) * tint * (a.metal > 0.5 ? 1 : fresnel(saturate(dot(v, normalize(v + sun))), 0.04) * (1 - a.rough * 0.7)) * shine(n, v, sun, max(a.rough, 0.12)) * (a.metal > 0.5 ? fresnel(nv, 0.6) / 0.6 : 1);
            if (rnd() < body) { float3 h = facet(n, v, a.rough); nd = reflect(rd, h); if (dot(nd, n) <= 0) nd = normalize(nd - 2 * n * dot(nd, n) + n * 0.01); nt *= a.metal > 0.5 ? lerp(a.base, 1, pow(1 - saturate(dot(h, v)), 5)) : 1; glassy = a.rough < 0.12; }
            else {
                bool behind = rnd() < a.thin * 0.5; float3 f = behind ? -n : n; nd = cosine(f); if (behind) o = p - n * eps * 2.5; nt *= a.base; wait += a.base * saturate(dot(f, sun)) / PI; if (behind) { nl = 1; }
            }
        }
        wait *= through * sunny; next_o = o; next_d = nd; next_t = nt; bounce++; mirror = glassy; guide = guide && glassy && a.rough < 0.05 && a.metal > 0.5; spread = grain * (glassy ? 1.5 : 12);
        float keep = max(next_t.r, max(next_t.g, next_t.b)); if (bounce > 2) { if (rnd() > keep) { next_t = 0; bounce = BOUNCES; } else next_t /= max(keep, 1e-3); }
        if (sun.y > -0.02 && dot(wait, 1) > 1e-5) { shadow = true; ro = o; float2 r = float2(rnd(), rnd()); float3 x, y; frame_of(sun, x, y); rd = normalize(sun + (x * cos(r.x * 6.283) + y * sin(r.x * 6.283)) * sqrt(r.y) * 0.0047); t = 0; long_ = 0; }
        else { if (bounce >= BOUNCES) { over = true; break; } ro = next_o; rd = next_d; through = next_t; t = 0; long_ = 0; }
    }
    // Rays that got lost close to the horizon.
    if (!over && !shadow) all += through * dome(normalize(float3(rd.x, max(rd.y, 0.01), rd.z))) * 0.8;
    if (any(isnan(all)) || any(isinf(all))) all = 0;
    sum_[slot] += float4(all, 1); skin_[slot] += float4(first, first_t); way_[slot] += float4(side, fog);
}
