#define CAM float3(-1.0, 1.29, -1.55)
#define LOOK float3(0.10, 1.125, -0.08)
#define FOCUS float3(-0.045, 1.266, -0.121)
#define LENS 65.0
#define FSTOP 3.5
#define SUN float2(-80.0, 17.0)
#define CLOUDS 0.55
#define HAZE 0.00006
#define TOP 45.0
#define FAR 3000.0
#define EV 0.45

static const float3 CATPOS = float3(0.06, 0.9, -0.02);
static const float HS = 1.2;
static const float3 HEADPOS = float3(0.0, 0.362, 0.092);
static const float3 EYEPOS = float3(0.0215, 0.003, 0.0345);
static const float2 HR = float2(0.945, -0.329);
static const float2 HF = float2(0.329, 0.945);

float3 toBody(float3 p)
{
    float3 q = p - CATPOS;
    return float3(dot(q.xz, float2(0.6, -0.8)), q.y, dot(q.xz, float2(-0.8, -0.6)));
}

float3 toHead(float3 q)
{
    float3 a = q - HEADPOS;
    float3 h = float3(dot(a.xz, HR), a.y, dot(a.xz, HF));
    return float3(h.x + 0.06 * h.y, h.y - 0.06 * h.x, h.z) / HS;
}

float bodyForm(float3 q)
{
    float3 a = float3(abs(q.x), q.y, q.z - q.x * 0.12);
    float d = ellipsoid(q - float3(0, 0.090, -0.09), float3(0.098, 0.090, 0.100));
    d = melt(d, limb(q, float3(0, 0.12, -0.075), float3(0, 0.225, 0.015), 0.092, 0.068), 0.04);
    d = melt(d, ellipsoid(q - float3(0, 0.225, 0.045), float3(0.058, 0.085, 0.052)), 0.03);
    d = melt(d, limb(q, float3(0, 0.25, 0.026), float3(0.004, 0.335, 0.056), 0.054, 0.041), 0.03);
    d = melt(d, ellipsoid(a - float3(0.045, 0.2, 0.03), float3(0.031, 0.06, 0.04)), 0.025);
    d = melt(d, ellipsoid(a - float3(0.074, 0.072, -0.045), float3(0.044, 0.070, 0.086)), 0.012);
    d = melt(d, limb(a, float3(0.074, 0.018, -0.05), float3(0.080, 0.015, 0.045), 0.019, 0.016), 0.010);
    float leg = limb(a, float3(0.037, 0.19, 0.055), float3(0.031, 0.09, 0.070), 0.031, 0.021);
    leg = melt(leg, limb(a, float3(0.031, 0.09, 0.070), float3(0.028, 0.022, 0.076), 0.020, 0.0165), 0.010);
    leg = melt(leg, ellipsoid(a - float3(0.028, 0.017, 0.090), float3(0.020, 0.016, 0.025)), 0.008);
    float3 t = float3(abs(a.x - 0.028), a.y, a.z);
    leg = melt(leg, sphere(t - float3(0.0055, 0.011, 0.110), 0.0082), 0.003);
    leg = melt(leg, sphere(t - float3(0.0150, 0.010, 0.103), 0.0076), 0.003);
    d = melt(d, leg, 0.012);
    float tail = limb(q, float3(0.03, 0.035, -0.165), float3(0.115, 0.022, -0.115), 0.023, 0.019);
    tail = melt(tail, limb(q, float3(0.115, 0.022, -0.115), float3(0.132, 0.020, 0.0), 0.019, 0.018), 0.012);
    tail = melt(tail, limb(q, float3(0.132, 0.020, 0.0), float3(0.100, 0.019, 0.095), 0.018, 0.0165), 0.012);
    tail = melt(tail, limb(q, float3(0.100, 0.019, 0.095), float3(0.045, 0.018, 0.140), 0.0165, 0.013), 0.012);
    return melt(d, tail, 0.006);
}

float earForm(float3 a)
{
    float3 e = a - float3(0.026, 0.028, -0.003);
    float2 ax = float2(0.322, 0.947);
    float up = dot(e.xy, ax);
    float si = dot(e.xy, float2(ax.y, -ax.x));
    float zz = e.z + 0.10 * up;
    float si2 = si * 0.93 - zz * 0.35;
    zz = zz * 0.93 + si * 0.35;
    float f = saturate(1.0 - up / 0.046);
    float w = 0.0195 * pow(f + 0.0001, 0.8);
    float bowl = 20.0 * si2 * si2 - 0.004;
    float3 m = float3(abs(si2) - w, abs(zz - bowl) - 0.0007, max(up - 0.046, -0.003 - up));
    return (length(max(m, 0.0)) + min(max(m.x, max(m.y, m.z)), 0.0) - 0.0014) * 0.65;
}

float eyeHole(float3 a)
{
    float3 e = a - EYEPOS;
    float2 g = float2(e.x * 0.97 + e.y * 0.24, e.y * 0.97 - e.x * 0.24);
    float r = 0.0130;
    float open = g.y > 0.0 ? g.y * 1.14 : -g.y;
    float lens = length(float2(g.x, open + 0.0046)) - r;
    return max(lens, -e.z);
}

float headForm(float3 h)
{
    float3 a = float3(abs(h.x), h.yz);
    float d = ellipsoid(h - float3(0, 0.005, 0), float3(0.046, 0.042, 0.047));
    d = melt(d, ellipsoid(a - float3(0.027, -0.014, 0.012), float3(0.025, 0.022, 0.028)), 0.012);
    d = melt(d, limb(h, float3(0, 0.014, 0.034), float3(0, -0.008, 0.052), 0.013, 0.0078), 0.009);
    d = melt(d, ellipsoid(h - float3(0, -0.0325, 0.040), float3(0.0135, 0.0100, 0.0135)), 0.009);
    d = melt(d, ellipsoid(a - float3(0.0100, -0.0205, 0.0455), float3(0.0140, 0.0105, 0.0138)), 0.005);
    d = melt(d, sphere(a - EYEPOS, 0.0143), 0.005);
    d = melt(d, earForm(a), 0.006);
    d = carve(d, eyeHole(a), 0.0012);
    return d;
}

void addCat(inout float2 all, float3 p)
{
    float3 q = toBody(p);
    float bound = length(q - float3(0, 0.2, 0)) - 0.29;
    if (bound < 0.08)
    {
        float3 h = toHead(q);
        float3 a = float3(abs(h.x), h.yz);
        float db = bodyForm(q);
        float dh = headForm(h) * HS;
        float d = melt(db, dh, 0.010);
        if (d < 0.045)
        {
            float w = 1.0 - smoothstep(0.054, 0.082, length(h - float3(0, 0.012, 0)));
            w = max(w, smoothstep(-0.015, 0.015, h.y));
            float3 core = float3(0, clamp(q.y, 0.06, 0.3), lerp(-0.07, 0.035, saturate((q.y - 0.08) / 0.17)));
            float3 sway = float3(noise(q * 24.0) - 0.5, 0.0, noise(q * 24.0 + 9.0) - 0.5);
            float3 cb = normalize(q - core + 0.0001) + 2.3 * normalize(float3(q.x * 1.5, -1.0, -0.25) + 0.6 * sway);
            float3 ch = normalize(h + 0.0001) + 1.5 * normalize(h - float3(0, -0.008, 0.058) + 0.0001);
            float3 cq = float3(ch.x * HR.x + ch.z * HF.x, ch.y, ch.x * HR.y + ch.z * HF.y);
            float3 comb = lerp(cb, cq, w);
            float hb = lerp(0.004, 0.012, smoothstep(0.025, 0.10, q.y));
            hb += 0.004 * smoothstep(0.15, 0.20, q.y) * smoothstep(0.02, 0.07, q.z) * (1.0 - smoothstep(0.23, 0.28, q.y));
            hb = lerp(hb, 0.008, smoothstep(0.25, 0.30, q.y));
            float hh = lerp(0.010, 0.0032, smoothstep(0.0, 0.035, h.z));
            hh = lerp(hh, 0.0014, smoothstep(0.034, 0.046, h.y));
            float ring = length(a.xy - EYEPOS.xy);
            if (h.z > 0.0) hh = lerp(0.0008, hh, smoothstep(0.0125, 0.021, ring));
            hh = lerp(0.0006, hh, smoothstep(0.008, 0.018, length(h - float3(0, -0.0105, 0.0600))));
            float high = lerp(hb, hh, w);
            d += (noise(q * float3(34.0, 20.0, 34.0)) - 0.5) * 0.005 * (1.0 - w) * smoothstep(0.03, 0.10, q.y);
            d = fur(q, d, comb, high, 3.0);
        }
        else d -= 0.026;
        add(all, d, 1.0);

        float hbnd = (length(h) - 0.09) * HS;
        if (hbnd < 0.05)
        {
            add(all, sphere(a - EYEPOS, 0.0128) * HS, 2.0);
            float3 n = h - float3(0, -0.0098, 0.0616);
            n.x /= 1.0 + clamp(n.y * 75.0, -0.45, 0.3);
            float nose = ellipsoid(n, float3(0.0080, 0.0056, 0.0054)) * 0.7;
            float3 na = float3(abs(n.x), n.yz);
            nose = carve(nose, ellipsoid(na - float3(0.0042, -0.0014, 0.0044), float3(0.0016, 0.0011, 0.0026)), 0.0008);
            add(all, nose * HS, 3.0);
            float s = h.x > 0.0 ? 1.0 : -1.0;
            float wh = 1.0;
            [loop] for (int i = 0; i < 5; i++)
            {
                float k = float(i);
                float3 r0 = float3(0.015, -0.0245 + k * 0.0026, 0.052 - 0.001 * k);
                float3 r2 = float3(0.080 - 0.004 * abs(k - 2.0), -0.050 + k * 0.0135 + s * 0.003 * sin(k * 2.3), 0.030 + 0.004 * sin(k * 3.1 + s));
                float3 r1 = (r0 + r2) * 0.5 + float3(0, 0.0055, 0.006);
                wh = min(wh, limb(a, r0, r1, 0.00032, 0.00026));
                wh = min(wh, limb(a, r1, r2, 0.00026, 0.00010));
            }
            wh = min(wh, limb(a, float3(0.018, 0.019, 0.042), float3(0.034, 0.058, 0.050), 0.00026, 0.0001));
            wh = min(wh, limb(a, float3(0.021, 0.018, 0.041), float3(0.047, 0.047, 0.048), 0.00026, 0.0001));
            add(all, (wh + 0.00006) * HS * 0.9, 5.0);
        }
        else add(all, edge(hbnd) + 0.01, 1.0);
    }
    else add(all, edge(bound) + 0.03, 1.0);
}

float landHigh(float2 x)
{
    float far1 = smoothstep(70.0, 500.0, x.y);
    return far1 * 34.0 * fbm(x * 0.006, 3);
}

float2 map(float3 p)
{
    float2 all = float2(100000.0, 0.0);
    float g = p.y - landHigh(p.xz);
    add(all, g * 0.75, 11.0);

    // garden trees and shrubs, far out of focus
    if (p.z > 9.0 && p.z < 260.0)
    {
        float size = 9.0;
        float2 c = floor(p.xz / size);
        float2 mid = (c + 0.5) * size;
        float2 q = p.xz - mid;
        float2 e = size * 0.5 - abs(q);
        float2 rnd = hash2(c);
        q -= (rnd - 0.5) * size * 0.35;
        float y = p.y - landHigh(mid);
        float grow = 0.55 + 0.6 * hash(c + 7.3);
        if (hash(c + 3.1) > 0.3)
        {
            float3 k = float3(q.x, y - 3.3 * grow, q.y);
            float t = ellipsoid(k, float3(2.3, 2.7, 2.3) * grow);
            if (t < 1.5) t += (fbm(p * 1.3, 3) - 0.5) * 1.5;
            add(all, t * 0.6, 12.0);
            add(all, capsule(float3(q.x, y, q.y), float3(0, 0, 0), float3(0.1, 3.0, 0), 0.14), 16.0);
        }
        add(all, edge(min(e.x, e.y)) + 0.5, 12.0);
    }
    else if (p.z <= 9.0) add(all, edge(9.0 - p.z) + 0.3, 12.0);

    // the house
    float house = box(p - float3(0, 1.4, -2.0), float3(2.9, 1.6, 2.5), 0.0);
    if (house < 0.5)
    {
        float2 op = p.xy - float2(-0.15, 1.555);
        float o = box2(op, float2(0.77, 0.69), 0.004);
        float wall = max(-o, abs(p.z - 0.08) - 0.22);
        wall = max(wall, max(abs(p.x) - 2.7, abs(p.y - 1.35) - 1.45));
        if (wall < 0.05) wall += (fbm(p * 9.0, 2) - 0.5) * 0.005 + (noise(p * 130.0) - 0.5) * 0.0007;
        add(all, wall * 0.9, 8.0);
        add(all, box(p - float3(0, 2.72, -2.0), float3(2.7, 0.1, 2.2), 0.0), 15.0);
        add(all, box(float3(abs(p.x) - 2.6, p.y - 1.35, p.z + 2.0), float3(0.1, 1.45, 2.2), 0.0), 15.0);

        // window joinery
        float win = max(o - 0.01, abs(p.z - 0.17) - 0.05);
        if (win < 0.2)
        {
            float ring = max(o, -o - 0.045);
            float fr = max(ring, abs(p.z - 0.175) - 0.035);
            float ring2 = max(o + 0.045, -o - 0.082);
            fr = min(fr, max(ring2, abs(p.z - 0.172) - 0.022));
            float3 m = p - float3(-0.15, 1.555, 0.170);
            float mull = box(m, float3(0.040, 0.66, 0.024), 0.004);
            mull = min(mull, box(m - float3(0.006, 0, -0.027), float3(0.016, 0.655, 0.007), 0.004));
            fr = min(fr, mull);
            fr = min(fr, box(p - float3(-0.15, 1.56, 0.172), float3(0.71, 0.012, 0.014), 0.003));
            if (fr < 0.02) fr += (noise(float3(p.x * 40.0, p.y * 40.0, p.z * 40.0)) - 0.5) * 0.0012;
            add(all, fr * 0.85, 7.0);
            float3 l = p - float3(-0.144, 1.20, 0.131);
            float br = box(l, float3(0.010, 0.034, 0.003), 0.002);
            br = min(br, limb(l, float3(0, 0, 0), float3(0, 0, -0.022), 0.005, 0.005));
            br = melt(br, limb(l, float3(0, 0, -0.022), float3(0.010, -0.065, -0.026), 0.0055, 0.0042), 0.004);
            add(all, br, 13.0);
        }
        else add(all, edge(win) + 0.05, 7.0);

        // the old sill: two boards with a worn joint
        float3 s = p - float3(-0.15, 0.8825, -0.04);
        float sill = box(s, float3(0.86, 0.0175, 0.18), 0.005);
        if (sill < 0.03)
        {
            float joint = p.z + 0.062 + (noise(float2(p.x * 5.0, 2.0)) - 0.5) * 0.004;
            sill = carve(sill, max(abs(joint) - 0.0013, 0.889 - p.y), 0.002);
            float grain = noise(float3(p.x * 5.0, p.y * 90.0, p.z * 170.0 + 5.0 * noise(p.xz * float2(4.0, 12.0))));
            sill += 0.0011 * smoothstep(0.55, 0.95, grain);
            float crack = abs(noise(float2(p.x * 2.6, p.z * 26.0)) - 0.5);
            sill += 0.0034 * (1.0 - smoothstep(0.0, 0.030, crack)) * smoothstep(0.35, 0.55, noise(p.xz * float2(3.0, 9.0) + 4.0));
            sill += (noise(p * 38.0) - 0.5) * 0.0016;
            sill *= 0.75;
        }
        add(all, sill, 6.0);
        add(all, box(p - float3(-0.15, 0.848, -0.158), float3(0.83, 0.018, 0.018), 0.006), 7.0);

        addCat(all, p);

        // a little clay pot with a herb
        float3 k = p - float3(0.47, 0.9, 0.005);
        float pb = length(k - float3(0, 0.13, 0)) - 0.20;
        if (pb < 0.1)
        {
            float rr = length(k.xz);
            float outer = 0.040 + 0.16 * k.y;
            float pot = max(rr - outer, max(-k.y, k.y - 0.088));
            pot = min(pot, max(rr - 0.0585, abs(k.y - 0.080) - 0.012) );
            pot = max(pot, -max(rr - outer + 0.006, 0.02 - k.y));
            pot += (noise(k * 60.0) - 0.5) * 0.0008;
            add(all, pot * 0.85 - 0.001, 9.0);
            add(all, max(rr - min(0.050, outer - 0.004), abs(k.y - 0.045) - 0.032 - 0.004 * noise(k * 120.0)) * 0.8, 14.0);
            float crown = ellipsoid(k - float3(-0.008, 0.165, 0.0), float3(0.082, 0.078, 0.078));
            crown += (fbm(k * 22.0, 2) - 0.5) * 0.045;
            add(all, leaves(k, crown * 0.8, 0.021, 5.0), 10.0);
            float2 st = float2(abs(k.x) - 0.012, k.z);
            add(all, max(length(st - 0.1 * (k.y - 0.07)) - 0.0018, abs(k.y - 0.12) - 0.05) * 0.9, 10.0);
        }
        else add(all, edge(pb) + 0.04, 10.0);
    }
    else add(all, edge(house) + 0.2, 8.0);
    return all;
}

Mat furMat(float3 p)
{
    float3 q = toBody(p);
    float3 h = toHead(q);
    float3 a = float3(abs(h.x), h.yz);
    float w = 1.0 - smoothstep(0.054, 0.080, length(h - float3(0, 0.012, 0)));
    w = max(w, smoothstep(-0.015, 0.015, h.y));
    float n1 = fbm(q * 18.0, 3);
    float n2 = noise(q * float3(300.0, 45.0, 300.0));
    float3 ginger = lerp(float3(0.58, 0.28, 0.095), float3(0.68, 0.39, 0.175), n1);
    float3 deep = float3(0.34, 0.120, 0.030);
    float3 cream = float3(0.74, 0.60, 0.44);

    // body bands across the spine, rings on legs and tail
    float t = dot(q, float3(0, 0.77, 0.64));
    float band = sin(t * 165.0 + (n1 - 0.5) * 5.0 + abs(q.x) * 14.0);
    float legs = smoothstep(0.02, 0.05, q.z) * (1.0 - smoothstep(0.13, 0.18, q.y));
    band = lerp(band, sin(q.y * 210.0 + (n1 - 0.5) * 6.0), legs);
    float tail = smoothstep(0.100, 0.112, q.x + max(q.z - 0.03, 0.0) * 0.7) * (1.0 - smoothstep(0.04, 0.05, q.y));
    band = lerp(band, sin((q.z - q.x * 0.6) * 190.0 + n1 * 3.0), tail);
    float sb = smoothstep(-0.05, 0.55, band + (n2 - 0.5) * 0.35);
    float front = smoothstep(0.045, 0.085, q.z) * smoothstep(0.15, 0.2, q.y) * (1.0 - smoothstep(0.02, 0.055, abs(q.x)));
    sb *= 1.0 - 0.75 * front;
    float3 body = lerp(ginger, deep, sb * 0.92);
    body = lerp(body, cream, front * 0.55);
    body = lerp(body, cream, 0.6 * (1.0 - smoothstep(0.012, 0.034, q.y + (n1 - 0.5) * 0.02)) * (1.0 - tail));

    // face: M on the brow, lines from the eyes, pale muzzle
    float brow = smoothstep(0.016, 0.024, h.y) * smoothstep(-0.025, 0.0, h.z);
    float mm = sin(a.x * 520.0 + 1.1 + (n1 - 0.5) * 3.0 - h.y * 40.0);
    float ck = smoothstep(0.029, 0.037, a.x) * (1.0 - smoothstep(0.012, 0.02, h.y));
    float cl = sin(h.y * 390.0 + a.x * 130.0 + (n1 - 0.5) * 4.0);
    float sh = brow * smoothstep(0.0, 0.6, mm + (n2 - 0.5) * 0.3) + ck * smoothstep(0.1, 0.7, cl + (n2 - 0.5) * 0.3);
    float3 face = lerp(ginger, deep, saturate(sh) * 0.88);
    float muz = 1.0 - smoothstep(0.75, 1.25, length((a - float3(0.008, -0.026, 0.045)) / float3(0.020, 0.0155, 0.026)) + (n1 - 0.5) * 0.4);
    face = lerp(face, cream, muz * 0.85);
    float2 ev = a.xy - EYEPOS.xy;
    float er = length(ev * float2(0.92, 1.15));
    float infront = smoothstep(0.015, 0.03, h.z);
    face = lerp(face, cream, 0.38 * infront * (1.0 - smoothstep(0.0130, 0.0200, er)));
    float hole = eyeHole(a);
    face = lerp(face, float3(0.055, 0.025, 0.016), infront * (1.0 - smoothstep(0.0009, 0.0024, hole)));
    // whisker spots and mouth
    float spots = smoothstep(0.35, 0.8, sin(h.y * 1900.0) * sin(a.x * 1500.0 + 0.6));
    face = lerp(face, float3(0.22, 0.10, 0.05), 0.35 * spots * muz * smoothstep(0.007, 0.011, a.x) * step(h.y, -0.014));
    float my = -0.0245 - 0.0042 * sin(saturate(a.x / 0.014) * 2.2);
    float mouth = (1.0 - smoothstep(0.0003, 0.0010, abs(h.y - my))) * (1.0 - smoothstep(0.008, 0.013, a.x));
    mouth = max(mouth, (1.0 - smoothstep(0.0003, 0.0010, a.x)) * step(h.y, -0.013) * step(-0.0235, h.y));
    face = lerp(face, float3(0.16, 0.070, 0.045), mouth * smoothstep(0.03, 0.045, h.z) * 0.75);
    // inside of the ears
    float2 el = a.xy - float2(0.026, 0.028);
    float along = dot(el, float2(0.322, 0.947));
    float side = dot(el, float2(0.947, -0.322));
    float wid = 0.0195 * pow(saturate(1.0 - along / 0.046) + 0.0001, 0.8);
    float inner = smoothstep(0.007, 0.014, along) * (1.0 - smoothstep(0.55, 0.85, abs(side) / max(wid, 0.001)));
    inner *= smoothstep(-0.012, -0.007, h.z + along * 0.10);
    face = lerp(face, lerp(float3(0.52, 0.26, 0.19), cream, 0.45 * n2), inner * 0.85);

    float3 col = lerp(body, face, w) * (0.91 + 0.16 * n2);
    Mat m = matte(col, 0.6);
    m.thin = 0.3;
    return m;
}

Mat mat(float id, float3 p, float3 n)
{
    Mat m = matte(float3(0.3, 0.3, 0.3), 0.85);
    if (id < 1.5) m = furMat(p);
    else if (id < 2.5)
    {
        float3 h = toHead(toBody(p));
        float3 e = float3(abs(h.x), h.yz) - EYEPOS;
        float rad = length(e.xy) / 0.0128;
        float ang = atan2(e.y, e.x);
        float rays = noise(float2(ang * 13.0, rad * 3.0)) * 0.6 + noise(float2(ang * 31.0, rad * 6.0 + 9.0)) * 0.4;
        float3 iris = lerp(float3(0.30, 0.25, 0.045), float3(0.52, 0.27, 0.035), smoothstep(0.25, 0.8, rad));
        iris *= 0.55 + 0.9 * rays;
        iris *= 1.0 - 0.9 * smoothstep(0.78, 0.94, rad);
        float pup = length(e.xy / float2(0.0038, 0.0078));
        iris = lerp(float3(0.003, 0.003, 0.003), iris, smoothstep(0.93, 1.10, pup));
        m = matte(iris, 0.12);
        m.coat = 1.0;
    }
    else if (id < 3.5)
    {
        float3 h = toHead(toBody(p));
        float f = noise(h * 1500.0);
        float3 c = lerp(float3(0.52, 0.235, 0.185), float3(0.62, 0.32, 0.26), f);
        float3 a = float3(abs(h.x), h.yz) - float3(0.0042, -0.0114, 0.0640);
        c *= lerp(0.12, 1.0, smoothstep(0.0006, 0.0014, length(a.xy * float2(0.75, 1.2))));
        m = matte(c, 0.42);
        m.coat = 0.25;
    }
    else if (id < 5.5)
    {
        m = matte(float3(0.78, 0.74, 0.68), 0.35);
        m.thin = 0.3;
    }
    else if (id < 6.5)
    {
        float2 u = p.xz;
        float bend = noise(u * float2(4.0, 12.0));
        float gr = noise(float3(u.x * 5.0, p.y * 90.0, u.y * 170.0 + 5.0 * bend));
        float fine = noise(float2(u.x * 28.0, u.y * 900.0 + p.y * 700.0));
        float big = fbm(u * float2(3.0, 9.0), 3);
        float3 c = lerp(float3(0.27, 0.165, 0.092), float3(0.115, 0.062, 0.032), smoothstep(0.3, 0.8, gr));
        c *= 0.65 + 0.7 * fine;
        c = lerp(c, float3(0.30, 0.25, 0.195) * (0.75 + 0.5 * fine), 0.65 * smoothstep(0.40, 0.66, big));
        float crackc = abs(noise(float2(u.x * 2.6, u.y * 26.0)) - 0.5);
        c *= lerp(0.25, 1.0, max(smoothstep(0.004, 0.030, crackc), 1.0 - smoothstep(0.35, 0.55, noise(u * float2(3.0, 9.0) + 4.0))));
        c *= lerp(1.0, 0.45, smoothstep(0.60, 0.72, fbm(u * 7.0 + 3.7, 3)));
        float front = smoothstep(-0.195, -0.214, p.z);
        c = lerp(c, float3(0.29, 0.18, 0.10), front * 0.5 * noise(p * 30.0));
        c *= lerp(0.35, 1.0, smoothstep(0.001, 0.004, abs(p.z + 0.062)));
        float chip = fbm(float2(u.x * 11.0, u.y * 28.0) + 11.0, 3);
        float keep = 0.6 * smoothstep(0.66, 0.70, chip) * smoothstep(0.03, 0.10, p.z);
        c = lerp(c, float3(0.52, 0.49, 0.42) * (0.8 + 0.2 * fine), keep);
        m = matte(c, 0.52 + 0.25 * big);
        m.coat = 0.12 * (1.0 - keep) * smoothstep(0.4, 0.6, bend);
    }
    else if (id < 7.5)
    {
        float chip = fbm(p * float3(75.0, 28.0, 75.0), 3);
        float gr = noise(float3(p.x * 160.0, p.y * 7.0, p.z * 160.0));
        float3 paint = float3(0.60, 0.575, 0.50) * (0.82 + 0.2 * fbm(p * 7.0, 3)) * (0.94 + 0.08 * gr);
        float3 wood = lerp(float3(0.20, 0.13, 0.08), float3(0.10, 0.06, 0.035), gr);
        float low = 0.05 * (1.0 - smoothstep(0.91, 0.97, p.y));
        float bare = smoothstep(0.735, 0.755, chip + low);
        float split = abs(noise(float2(p.x * 45.0 + p.z * 45.0, p.y * 3.0)) - 0.5);
        paint *= lerp(0.72, 1.0, smoothstep(0.004, 0.022, split));
        paint *= lerp(0.65, 1.0, smoothstep(0.90, 0.955, p.y + 0.02 * chip));
        m = matte(lerp(paint, wood, bare), lerp(0.42, 0.8, bare));
    }
    else if (id < 8.5)
    {
        float a = fbm(p * 2.3, 3);
        float b = fbm(p * 17.0, 3);
        float3 c = lerp(float3(0.43, 0.395, 0.33), float3(0.54, 0.505, 0.44), a);
        c *= 0.88 + 0.2 * b;
        c = lerp(c, float3(0.30, 0.25, 0.19), 0.5 * smoothstep(0.58, 0.72, a + 0.15 * b));
        m = matte(c, 0.9);
    }
    else if (id < 9.5)
    {
        float a = fbm(p * 26.0, 3);
        float3 c = lerp(float3(0.36, 0.145, 0.075), float3(0.27, 0.105, 0.058), a);
        c = lerp(c, float3(0.50, 0.42, 0.34), 0.55 * smoothstep(0.52, 0.7, fbm(p * float3(34.0, 15.0, 34.0) + 4.0, 3)));
        m = matte(c, 0.85);
    }
    else if (id < 10.5)
    {
        float a = noise(p * 55.0);
        m = matte(lerp(float3(0.045, 0.095, 0.022), float3(0.10, 0.155, 0.04), a), 0.48);
        m.thin = 0.45;
    }
    else if (id < 11.5)
    {
        if (p.z < 0.1 && p.z > -4.3 && abs(p.x) < 2.7)
        {
            float b = floor(p.x / 0.14);
            float gr = noise(float2(p.x * 110.0, p.z * 4.0 + b * 7.0));
            float gap = abs(frac(p.x / 0.14) - 0.5);
            float3 c = lerp(float3(0.20, 0.115, 0.06), float3(0.12, 0.065, 0.033), gr) * (0.75 + 0.5 * hash(float2(b, 2.0)));
            m = matte(c * lerp(1.0, 0.2, smoothstep(0.485, 0.495, gap)), 0.5);
        }
        else
        {
            float a = fbm(p.xz * 0.5, 3);
            float b = fbm(p.xz * 6.0, 3);
            float3 c = lerp(float3(0.050, 0.085, 0.022), float3(0.12, 0.125, 0.045), a);
            m = matte(c * (0.65 + 0.7 * b), 0.9);
        }
    }
    else if (id < 12.5)
    {
        float a = fbm(p * 2.2, 3);
        float kind = hash(floor(p.xz / 9.0) + 1.7);
        float3 c = lerp(float3(0.035, 0.070, 0.018), float3(0.095, 0.115, 0.030), kind);
        m = matte(c * (0.5 + a), 0.75);
        m.thin = 0.3;
    }
    else if (id < 13.5)
    {
        float a = fbm(p * 90.0, 3);
        m = matte(lerp(float3(0.52, 0.36, 0.15), float3(0.16, 0.10, 0.05), smoothstep(0.4, 0.7, a)), 0.36 + 0.25 * a);
        m.metal = 1.0;
    }
    else if (id < 14.5)
    {
        m = matte(float3(0.065, 0.042, 0.028) * (0.6 + 0.8 * noise(p * 220.0)), 0.95);
    }
    else if (id < 15.5)
    {
        m = matte(float3(0.52, 0.485, 0.42) * (0.9 + 0.15 * fbm(p * 2.0, 3)), 0.9);
    }
    else
    {
        m = matte(float3(0.10, 0.075, 0.05) * (0.6 + 0.7 * noise(p * float3(20.0, 4.0, 20.0))), 0.9);
    }
    return m;
}
