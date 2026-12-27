#define CAM float3(-2.9, 0.92, 6.6)
#define LOOK float3(-0.42, 0.80, -0.2)
#define FOCUS float3(-0.2, 0.6, 1.9)
#define LENS 35.0
#define FSTOP 5.6
#define SUN float2(207.0, -3.0)
#define CLOUDS 0.5
#define HAZE 0.00004
#define TOP 900.0
#define FAR 9500.0
#define EV -0.6

// ids: 1 ground, 2 bush, 3 stone, 4 wood pole, 5 city, 6 wire, 7 yucca trunk, 8 yucca tuft, 9 road post
// 10 paint, 11 glass, 12 tyre, 13 rim, 14 black, 15 head lamp, 16 disc, 17 caliper

float smx(float a, float b, float k)
{
    float h = max(k - abs(a - b), 0.0) / k;
    return max(a, b) + h * h * k * 0.25;
}
float bell(float x) { return exp(-x * x); }
float rb2(float2 p, float2 h, float r)
{
    float2 q = abs(p) - h + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}
float rb3(float3 p, float3 h)
{
    float3 q = abs(p) - h;
    return length(max(q, 0.0)) + min(max(q.x, max(q.y, q.z)), 0.0);
}
float3 toCar(float3 p)
{
    return float3(dot(p.xz, float2(0.9781, -0.2079)), p.y, dot(p.xz, float2(0.2079, 0.9781)));
}
// lamp outline seen from above: x = distance to its border, y = place along it
float2 lampShape(float a, float z)
{
    float2 s = float2(0.665, 2.02);
    float2 e = float2(0.80, 1.50) - s;
    float2 v = float2(a, z) - s;
    float t = saturate(dot(v, e) / dot(e, e));
    return float2(length(v - e * t) - lerp(0.055, 0.018, t), t);
}
float doorCut(float y, float z) { return rb2(float2(z - 0.08, y - 0.58), float2(0.64, 0.36), 0.08); }
float hoodCut(float a, float z) { return rb2(float2(a, z - 1.43), float2(0.585, 0.53), 0.13); }

float2 carMap(float3 q)
{
    float a = abs(q.x);
    float y = q.y;
    float z = q.z;
    float id = 10.0;

    // side outline
    float fr = max(saturate((z - 0.2) / 2.15), 0.0001);
    float yt = lerp(0.93, 0.435, pow(fr, 1.75));
    yt += 0.095 * bell((a - 0.75) / 0.17) * bell((z - 1.28) / 0.52);
    yt += 0.09 * bell((a - 0.77) / 0.18) * bell((z + 1.3) / 0.65);
    yt -= 0.05 * bell(a / 0.42) * bell((z - 1.5) / 0.5);
    // crease running from the windscreen pillar to the nose
    float creaseA = 0.32 + 0.17 * (1.95 - z);
    yt += 0.012 * bell((a - creaseA) / 0.035) * smoothstep(0.85, 1.05, z) * (1.0 - smoothstep(1.85, 2.15, z));

    // top outline
    float nz = saturate((z - 1.2) / 1.15);
    float tz = saturate((-1.4 - z) / 0.8);
    float up = saturate((y - 0.55) / 0.4);
    float w = 0.97 - 0.035 * bell((z - 0.1) / 0.6) - 0.42 * nz * nz * nz - 0.10 * tz * tz;
    w -= 0.10 * up * up + 0.05 * saturate((0.5 - y) / 0.3);
    // sharp shoulder line and tucked-in lower door
    w += 0.010 * bell((y - 0.80 - 0.03 * z) / 0.035) * bell((z + 0.1) / 0.75);
    w -= 0.028 * bell((y - 0.40) / 0.12) * bell((z - 0.05) / 0.60);

    float d = smx(a - w, y - yt, 0.09);
    float zf = 2.34 - 0.30 * a * a - 1.5 * (y - 0.36) * (y - 0.36) - 0.55 * max(y - 0.40, 0.0);
    d = smx(d, z - zf, 0.10);
    d = smx(d, -2.2 + 0.15 * a * a + 0.35 * saturate(0.6 - y) - z, 0.08);
    d = smx(d, 0.14 - y, 0.05);

    // cabin
    float fz = max(z + 0.15, 0.0) / 1.1 + 0.0001;
    float rz = max(-0.15 - z, 0.0) / 1.55 + 0.0001;
    float yc = 1.205 - 0.33 * pow(fz, 1.7) - 0.24 * pow(rz, 1.6) - 0.09 * a * a;
    float cw = saturate((z - 0.2) / 0.9);
    float wc = 0.76 - 0.62 * (y - 0.88) - 0.22 * cw * cw - 0.22 * saturate((-0.5 - z) / 1.3);
    float c = smx((a - wc) * 0.85, (y - yc) * 0.88, 0.06);
    c = max(c, 0.6 - y);

    float screenG = max(a - wc + 0.055, 0.14 - z);
    float sideG = max(max(0.945 - y, y - yc + 0.035), max(z - 0.66, -0.62 - z));
    float glassD = ((a - wc) > (y - yc)) ? sideG : screenG;
    if (c < d - 0.004)
    {
        if (glassD < 0.0) id = 11.0;
        c += 0.004 * (1.0 - smoothstep(0.002, 0.006, abs(glassD)));
    }
    else
    {
        if (a > 0.6)
        {
            d += 0.004 * (1.0 - smoothstep(0.002, 0.005, abs(doorCut(y, z))));
            // joint between bumper and wing, from the arch forward to the lamp
            float bump = abs(y - 0.50 - 0.16 * (1.75 - z));
            d += 0.004 * (1.0 - smoothstep(0.002, 0.005, bump)) * step(1.55, z);
        }
        if (y > yt - 0.06)
        {
            d += 0.004 * (1.0 - smoothstep(0.002, 0.005, abs(hoodCut(a, z))));
            float hl = lampShape(a, z).x;
            if (hl < 0.0) id = 15.0;
            d += 0.003 * (1.0 - smoothstep(0.002, 0.005, abs(hl)));
        }
    }
    d = melt(d, c, 0.03);

    // wheel arches
    float zc = (z > -0.075) ? 1.25 : -1.40;
    float2 wv = float2(z - zc, y - 0.345);
    float wr = length(wv);
    float hole = max(wr - 0.385, 0.58 - a);
    if (-hole > d) id = 14.0;
    d = smx(d, -hole, 0.012);

    // front openings, with a central pillar
    hole = max(rb2(float2(a - 0.385, y - 0.265 - 0.05 * a), float2(0.315, 0.092), 0.045), 2.08 - z);
    if (-hole > d) id = 14.0;
    d = smx(d, -hole, 0.014);

    // air outlet in the bonnet, deepest at its front edge
    float ductDeep = 0.075 * saturate((z - 1.62) / 0.24);
    hole = max(rb2(float2(a, z - 1.78 + 0.10 * a), float2(0.27, 0.075), 0.03), yt - ductDeep - y);
    if (-hole > d && z > 1.64) id = 14.0;
    d = smx(d, -hole, 0.010);

    // intake behind the door
    // a wedge that opens and deepens towards the rear wheel
    float wedge = saturate((0.22 - z) / 1.08);
    float wedgeY = abs(y - 0.665 - 0.05 * wedge) - (0.02 + 0.135 * wedge);
    hole = max(max(wedgeY * 0.95, -0.87 - z), w - 0.125 * wedge - a);
    if (-hole > d && z < -0.70) id = 14.0;
    d = smx(d, -hole, 0.016);

    float2 r = float2(d * 0.72, id);

    // splitter and sill
    float sp = smx(smx(a - w - 0.01, z - zf - 0.035, 0.1), abs(y - 0.135) - 0.011, 0.008);
    add(r, max(sp, 1.72 - z) * 0.72, 14.0);
    add(r, rb3(float3(a - 0.90, y - 0.15, z + 0.06), float3(0.035, 0.014, 0.88)) - 0.006, 14.0);

    // wheels
    if (wr < 0.6)
    {
        float ax = a - 0.815;
        float ty = rb2(float2(wr - 0.302, ax), float2(0.043, 0.125), 0.035);
        ty += 0.004 * (1.0 - smoothstep(0.003, 0.006, abs(abs(ax) - 0.035))) * step(0.33, wr);
        ty += 0.0015 * (1.0 - smoothstep(0.001, 0.003, abs(wr - 0.318)));
        add(r, ty * 0.9, 12.0);
        float rim = rb2(float2(wr - 0.253, ax), float2(0.012, 0.119), 0.005);
        float seg = 6.28318 / 5.0;
        float ang = atan2(wv.x, wv.y) + 0.3;
        ang -= seg * floor(ang / seg + 0.5);
        float su = cos(ang) * wr;
        float sv = abs(sin(ang) * wr);
        float spoke = max(abs(sv - (0.018 + 0.19 * su)) - (0.0185 - 0.022 * su), wr - 0.25);
        spoke = smx(spoke, abs(ax - (0.045 + 0.24 * wr)) - 0.018, 0.012);
        rim = min(rim, spoke * 0.85);
        rim = min(rim, rb2(float2(wr, ax - 0.06), float2(0.046, 0.03), 0.008));
        add(r, rim, 13.0);
        add(r, rb2(float2(wr, ax), float2(0.185, 0.014), 0.003), 16.0);
        float cal = max(max(abs(wr - 0.165) - 0.036, abs(ax - 0.008) - 0.042), wv.x + 0.09);
        add(r, cal, 17.0);
    }

    // mirrors, wiper
    float3 m = float3(a - 0.945, y - 0.985 - 0.12 * (a - 0.945), z - 0.54);
    float mir = ellipsoid(m, float3(0.108, 0.050, 0.080));
    mir = smx(mir, -m.z - 0.045, 0.012);
    add(r, mir * 0.8, 10.0);
    add(r, limb(float3(a, y, z), float3(0.74, 0.89, 0.60), float3(0.90, 0.968, 0.54), 0.030, 0.020), 14.0);
    // door handle blade
    add(r, limb(float3(a, y, z), float3(0.905, 0.80, -0.30), float3(0.915, 0.80, -0.47), 0.007, 0.011), 10.0);
    add(r, capsule(q, float3(-0.32, 0.912, 0.87), float3(0.24, 0.932, 0.85), 0.006), 14.0);
    return r;
}

float offRoad(float2 g) { return max(g.x - 2.2, -11.5 - g.x); }

float land(float2 g)
{
    float off = offRoad(g);
    float h = 0.0;
    if (off > -0.6)
    {
        float s = smoothstep(-0.1, 1.3, off + (noise(g * 1.7) - 0.5) * 0.5);
        h = s * (-0.07 + (fbm(g * 0.45, 3) - 0.5) * 0.22);
        h += (noise(g * 0.035) - 0.5) * 1.3 * smoothstep(3.0, 45.0, off);
    }
    float r = length(g);
    if (r > 1700.0)
    {
        float east = g.x / r;
        float m1 = smoothstep(6500.0, 8700.0, r) * smoothstep(-0.55, 0.15, east);
        float m2 = smoothstep(1800.0, 3700.0, r) * smoothstep(0.18, 0.6, east);
        if (m1 + m2 > 0.001)
        {
            float2 bent = g * 0.00042 + (noise(g * 0.0007 + 2.0) - 0.5) * 0.5;
            float body = fbm(bent * 1.4 + 11.0, 3);
            float crest = ridges(bent * 2.3 + 3.7, 4);
            float rg = lerp(body, crest, 0.38);
            h += m1 * (130.0 + 560.0 * rg) + m2 * 190.0 * rg * smoothstep(0.25, 0.7, body);
        }
    }
    return h;
}

float2 yucca(float3 q, float seed)
{
    float2 r = float2(limb(q, float3(0, -0.2, 0), float3(0.12, 1.9, 0.05), 0.17, 0.11), 7.0);
    r.x -= 0.03 * noise(q * 14.0);
    [loop] for (int i = 0; i < 8; i++)
    {
        float k = float(i);
        float h1 = hash(float2(k, seed));
        float an = k * 1.25 + seed * 2.0 + h1;
        float reach = 0.45 + 0.65 * h1;
        float3 s = float3(0.11, 1.15 + 0.095 * k, 0.05);
        float3 e = float3(cos(an) * reach, 1.95 + 0.19 * k + 0.55 * h1, sin(an) * reach);
        add(r, limb(q, s, e, 0.075, 0.06) - 0.02 * noise(q * 17.0), 7.0);
        float3 v = q - e - float3(0, 0.12, 0);
        float l = length(v);
        float tuft = l - 0.52;
        if (tuft < 0.2)
        {
            // stiff blades that all start in the middle of the head
            float3 dv = v / max(l, 0.01);
            float reach2 = 0.50 - 0.20 * noise(dv * 4.0 + k * 3.0);
            // each blade narrows to a tip, with open air between the tips
            float narrow = 0.46 + 0.42 * saturate(l / reach2);
            float blades = (narrow - noise(dv * 11.0 + k * 5.0)) * l / 13.0;
            tuft = min(max(l - reach2, blades), l - 0.09);
        }
        add(r, tuft * 0.5, 8.0);
    }
    r.x *= 0.8;
    return r;
}

float2 map(float3 p)
{
    float off = offRoad(p.xz);
    float r0 = length(p.xz);
    float g = p.y - land(p.xz);
    if (g < 0.1 && r0 < 25.0)
    {
        if (off < 0.0)
        {
            g -= 0.0025 * noise(p.xz * 120.0);
            // milled rumble strip just outside the white edge marking
            float cut = abs(frac(p.z / 0.30) - 0.5) * 0.30;
            float inStrip = 1.0 - smoothstep(0.13, 0.15, abs(p.x + 1.60));
            g += 0.011 * inStrip * (1.0 - smoothstep(0.045, 0.085, cut));
        }
        else g -= 0.012 * noise(p.xz * 28.0) + 0.004 * noise(p.xz * 90.0);
    }
    float2 all = float2(g * ((r0 > 1700.0) ? 0.6 : 0.8), 1.0);

    // car
    float3 q = toCar(p);
    float b = rb3(q - float3(0, 0.66, 0.05), float3(1.22, 0.78, 2.55));
    if (b < 0.4) { float2 cr = carMap(q); add(all, cr.x, cr.y); }
    else add(all, b + 0.08, 10.0);

    // loose stones along the shoulder
    if (r0 < 17.0 && off > -1.3)
    {
        if (p.y < 0.35)
        {
            float2 c = floor(p.xz / 0.36);
            float2 f = p.xz - (c + 0.5) * 0.36;
            float edge = 0.18 - max(abs(f.x), abs(f.y));
            float2 mv = (hash2(c) - 0.5) * 0.15;
            float hs = hash(c + 3.1);
            float keep = step((off > 0.2) ? 0.35 : 0.80, hash(c + 9.7));
            float rad = 0.012 + 0.075 * hs * hs * hs * ((off > 0.2) ? 1.0 : 0.35);
            float3 v = float3(f.x - mv.x, g - rad * 0.3, f.y - mv.y);
            float st = ellipsoid(v, rad * float3(1.1, 0.7, 0.85));
            if (st < 0.05) st -= rad * 0.35 * (noise(p * 34.0) - 0.5);
            if (keep > 0.5) add(all, st * 0.75, 3.0);
            add(all, max(edge, 0.0) + 0.035, 3.0);
        }
        else add(all, p.y - 0.25, 3.0);
    }

    // creosote and bursage
    if (r0 < 125.0)
    {
        if (p.y < 1.9)
        {
            float2 c = floor(p.xz / 3.9);
            float2 f = p.xz - (c + 0.5) * 3.9;
            float edge = 1.95 - max(abs(f.x), abs(f.y));
            float2 mid = (c + 0.5) * 3.9 + (hash2(c + 1.3) - 0.5) * 1.5;
            float hs = hash(c + 5.5);
            float size = 0.24 + 0.56 * hs * hs;
            float grow = noise(c * 0.45) * 0.6 + hash(c + 21.0) * 0.6;
            if (grow > 0.46 && offRoad(mid) > 1.5)
            {
                if (mid.x < 0.0) size *= 0.6;
                float3 v = float3(p.x - mid.x, p.y - land(mid) - size * 0.52, p.z - mid.y);
                float bu = length(v) - size * 1.25;
                if (bu < 0.3)
                {
                    // many thin stems fanning out of one root, small leaves broken up between them
                    float el = ellipsoid(v, size * float3(1.0, 0.72, 0.92));
                    el += (noise(p * 5.5) - 0.42) * 0.60 * size;
                    float3 bv = v + float3(0.0, size * 0.6, 0.0);
                    float lb = max(length(bv), 0.02);
                    float open = 0.52 + 0.26 * saturate(lb / (size * 1.3));
                    float stems = (open - noise(bv / lb * 13.0 + hs * 40.0)) * lb / 15.0;
                    float leaves = (0.67 - noise(p * 27.0)) * 0.026;
                    bu = max(el * 0.5, min(stems, max(leaves, -el * 0.5 - 0.16 * size)));
                }
                add(all, bu, 2.0);
            }
            add(all, max(edge, 0.0) + 0.16, 2.0);
        }
        else add(all, p.y - 1.6, 2.0);
    }

    // Joshua trees
    [loop] for (int i = 0; i < 4; i++)
    {
        float3 t = float3(13.6, 0.95, -13.4);
        if (i == 1) t = float3(20.5, 1.15, -38.0);
        if (i == 2) t = float3(12.5, 0.8, -66.0);
        if (i == 3) t = float3(41.0, 1.1, -44.0);
        float3 v = (p - float3(t.x, 0.0, t.z)) / t.y;
        float bt = length(v - float3(0, 2.0, 0)) - 2.6;
        if (bt < 0.5) { float2 y2 = yucca(v, float(i) + 1.0); add(all, y2.x * t.y, y2.y); }
        else add(all, (bt + 0.1) * t.y, 7.0);
    }

    // power poles
    float pb = rb3(p - float3(25.0, 5.0, -330.0), float3(1.9, 6.0, 420.0));
    if (pb < 1.5)
    {
        float z0 = p.z + 27.0;
        float n0 = floor(z0 / 62.0 + 0.5);
        float zr = z0 - n0 * 62.0;
        float3 v = float3(p.x - 25.0 - (hash(float2(n0, 2.0)) - 0.5) * 0.02 * p.y, p.y, zr);
        float pole = max(length(v.xz) - (0.17 - 0.006 * p.y), p.y - 10.3);
        pole = min(pole, rb3(v - float3(0, 9.5, 0.14), float3(1.25, 0.06, 0.05)));
        add(all, pole * 0.95, 4.0);
        float s = zr / 31.0;
        float wy = 9.68 - 0.95 * (1.0 - s * s);
        float wx = p.x - 25.0;
        float wd = length(float2(abs(abs(wx) - 0.65) - 0.5, p.y - wy)) - 0.007;
        add(all, wd * 0.95, 6.0);
    }
    else add(all, pb + 0.3, 4.0);

    // road side markers
    if (abs(p.x - 3.1) < 1.5 && p.z < 60.0 && p.z > -400.0)
    {
        float z1 = p.z + 11.0;
        float n1 = floor(z1 / 44.0 + 0.5);
        float lean = (hash(float2(n1, 7.0)) - 0.5) * 0.12;
        float3 v = float3(p.x - 3.1 - lean * p.y, p.y - 0.5, z1 - n1 * 44.0);
        add(all, (rb3(v, float3(0.045, 0.6, 0.008)) - 0.003) * 0.95, 9.0);
    }
    else add(all, rb3(p - float3(3.1, 0.6, -170.0), float3(0.4, 0.9, 226.0)) + 0.3, 9.0);

    // the city down the valley
    float cb = rb3(p - float3(0, 180, -6300), float3(900, 280, 300));
    if (cb < 120.0)
    {
        [loop] for (int j = 0; j < 8; j++)
        {
            float k = float(j);
            float3 h = hash3(float3(k, 4.0, 9.0));
            float tall = 45.0 + 125.0 * h.y;
            float3 c = float3((k - 3.7) * 165.0 + 80.0 * h.x, tall * 0.5, -6300.0 + 250.0 * (h.z - 0.5));
            add(all, rb3(p - c, float3(20.0 + 38.0 * h.z, tall * 0.5, 16.0)), 5.0);
            // a second, lower row and the wide casino podiums in front
            float low = 22.0 + 60.0 * h.x * h.z;
            float3 c2 = float3((k - 3.2) * 178.0 - 70.0 * h.y, low * 0.5, -6215.0 + 40.0 * h.x);
            add(all, rb3(p - c2, float3(14.0 + 24.0 * h.y, low * 0.5, 14.0)), 5.0);
            add(all, rb3(p - float3(c.x + 30.0, 7.0, -6150.0), float3(62.0, 8.0, 18.0)), 5.0);
        }
        float3 v = p - float3(-330, 0, -6250);
        float ne = max(length(v.xz) - 7.0, v.y - 340.0);
        ne = min(ne, ellipsoid(v - float3(0, 262, 0), float3(27, 17, 27)));
        add(all, ne * 0.8, 5.0);
        add(all, rb3(p - float3(60, 8, -6180), float3(820, 9, 40)), 5.0);
    }
    else add(all, cb + 50.0, 5.0);

    return all;
}

Mat groundMat(float3 p, float3 n)
{
    float2 g = p.xz;
    float off = offRoad(g);
    float r = length(g);
    float big = fbm(g * 0.23, 3);
    float fine = noise(g * 45.0);
    float grit = noise(g * 130.0);

    float3 sand = lerp(float3(0.27, 0.18, 0.115), float3(0.36, 0.265, 0.18), big);
    sand *= 0.72 + 0.35 * fine + 0.18 * grit;
    sand = lerp(sand, float3(0.13, 0.10, 0.08), smoothstep(0.62, 0.8, noise(g * 11.0)) * 0.5);
    float scrub = smoothstep(0.56, 0.72, noise(g * 0.42) * 0.6 + noise(g * 0.09) * 0.45);
    sand = lerp(sand, float3(0.10, 0.10, 0.055), scrub * smoothstep(90.0, 160.0, r) * 0.65);
    // from afar the brush closes up and the valley floor turns dark and mottled
    float3 plain = lerp(float3(0.075, 0.070, 0.048), float3(0.15, 0.115, 0.082), fbm(g * float2(0.006, 0.011), 3));
    sand = lerp(sand, plain, smoothstep(130.0, 700.0, r) * 0.88);
    if (r > 1700.0)
    {
        float strata = noise(float2(p.y * 0.012 + noise(g * 0.0025) * 4.0, 2.0));
        float3 rock = lerp(float3(0.15, 0.10, 0.08), float3(0.21, 0.145, 0.115), strata);
        rock *= 0.65 + 0.7 * fbm(g * 0.012, 4);
        sand = lerp(sand, rock, smoothstep(12.0, 60.0, p.y));
    }

    float3 tar = lerp(float3(0.062, 0.061, 0.060), float3(0.105, 0.100, 0.094), fbm(g * float2(0.9, 0.16), 3));
    tar *= 0.68 + 0.35 * fine + 0.38 * grit;
    float lane = min(abs(abs(g.x + 3.75) - 0.85), abs(abs(g.x + 7.45) - 0.85));
    tar *= 1.0 - 0.18 * bell(lane / 0.32);
    float rough = 0.88;
    if (r < 120.0)
    {
        float2 wg = g * 0.27 + (fbm(g * 1.3, 3) - 0.5) * 0.35;
        float cr = cells(wg).y;
        float seal = (1.0 - smoothstep(0.004, 0.011, cr)) * smoothstep(0.38, 0.5, noise(g * 0.3 + 4.0));
        tar = lerp(tar, float3(0.018, 0.018, 0.019), seal * 0.9);
        rough = lerp(rough, 0.5, seal);
        float stain = smoothstep(0.66, 0.8, fbm(g * 0.8 + 17.0, 3));
        tar *= 1.0 - 0.4 * stain;
    }

    // paint on the road
    float wob = (noise(g * float2(18.0, 6.0)) - 0.5) * 0.012;
    float wht = min(abs(g.x + 1.9), abs(g.x + 9.3)) - 0.055 + wob;
    float yel = abs(abs(g.x + 5.6) - 0.11) - 0.052 + wob;
    float wear = smoothstep(0.24, 0.52, noise(g * 38.0) * 0.55 + fbm(g * 2.3, 3) * 0.6);
    float soft = 0.004 + r * 0.0002;
    tar = lerp(tar, float3(0.56, 0.54, 0.50) * (0.8 + 0.2 * fine), (1.0 - smoothstep(0.0, soft, wht)) * wear);
    tar = lerp(tar, float3(0.50, 0.29, 0.035) * (0.8 + 0.2 * fine), (1.0 - smoothstep(0.0, soft, yel)) * wear);

    // sand blown over the edge
    float drift = off + (fbm(g * 1.1, 3) - 0.5) * 2.2 + (grit - 0.5) * 0.5;
    float cover = smoothstep(-0.55, 0.15, drift);
    cover = max(cover, 0.22 * smoothstep(-3.5, -0.5, off) * smoothstep(0.45, 0.7, fbm(g * 1.9 + 5.0, 3)));
    return matte(lerp(tar, sand, cover), lerp(rough, 0.95, cover));
}

Mat mat(float id, float3 p, float3 n)
{
    Mat m = groundMat(float3(300.0, 0.0, 0.0), float3(0, 1, 0));
    if (id < 1.5)
    {
        m = groundMat(p, n);
    }
    else if (id < 2.5)
    {
        float2 c = floor(p.xz / 3.9);
        float dry = hash(c + 31.0);
        float3 leaf = lerp(float3(0.13, 0.145, 0.065), float3(0.29, 0.24, 0.14), dry * dry);
        leaf *= 0.55 + 0.8 * noise(p * 21.0);
        leaf *= 0.55 + 0.45 * smoothstep(0.0, 0.5, p.y);
        m = matte(leaf, 0.85);
        m.thin = 0.3;
    }
    else if (id < 3.5)
    {
        float h = hash(floor(p.xz / 0.36));
        float3 col = lerp(float3(0.15, 0.115, 0.09), float3(0.36, 0.28, 0.21), h);
        m = matte(col * (0.7 + 0.5 * noise(p * 60.0)), 0.9);
    }
    else if (id < 4.5)
    {
        float grain = noise(float3(p.x * 40.0, p.y * 1.5, p.z * 40.0));
        m = matte(lerp(float3(0.07, 0.05, 0.035), float3(0.17, 0.13, 0.10), grain), 0.9);
    }
    else if (id < 5.5)
    {
        float2 w = floor(float2(p.x + p.z, p.y) / float2(7.0, 5.0));
        float lit = step(0.84, hash(w));
        float3 tone = lerp(float3(1.0, 0.62, 0.28), float3(0.75, 0.82, 1.0), hash(w + 40.0));
        float block = hash(floor(p.x / 90.0) + float2(3.0, 8.0));
        m = matte(lerp(float3(0.05, 0.05, 0.055), float3(0.13, 0.11, 0.10), block), 0.5);
        float spark = hash(w + 77.0);
        m.glow = tone * lit * (0.015 + 0.13 * spark * spark * spark);
    }
    else if (id < 6.5)
    {
        m = matte(float3(0.05, 0.05, 0.05), 0.5);
    }
    else if (id < 7.5)
    {
        m = matte(lerp(float3(0.09, 0.07, 0.05), float3(0.22, 0.17, 0.12), noise(p * float3(18.0, 30.0, 18.0))), 0.95);
    }
    else if (id < 8.5)
    {
        float k = noise(p * 16.0);
        m = matte(lerp(float3(0.10, 0.13, 0.055), float3(0.25, 0.24, 0.13), k), 0.6);
        m.thin = 0.25;
    }
    else if (id < 9.5)
    {
        float refl = step(0.88, p.y) * step(p.y, 1.02);
        m = matte(lerp(float3(0.55, 0.54, 0.50), float3(0.60, 0.33, 0.03), refl), 0.5);
        m.base *= 0.75 + 0.3 * noise(p * 13.0);
    }
    else
    {
        float3 q = toCar(p);
        float a = abs(q.x);
        float dust = smoothstep(0.55, 0.12, q.y) * (0.35 + 0.65 * fbm(q * 5.0, 3));
        float3 dustCol = float3(0.27, 0.20, 0.14);
        if (id < 10.5)
        {
            float3 red = float3(0.33, 0.006, 0.004);
            float seam = 0.0;
            if (a > 0.6 && q.y < 0.95)
                seam = 1.0 - smoothstep(0.0015, 0.004, abs(doorCut(q.y, q.z)));
            if (n.y > 0.55 && q.z > 0.88)
                seam = max(seam, 1.0 - smoothstep(0.0015, 0.004, abs(hoodCut(a, q.z))));
            red = lerp(red, float3(0.012, 0.004, 0.004), seam);
            m = matte(lerp(red, dustCol, dust * 0.10), 0.16 + 0.15 * dust);
            m.coat = 1.0 - 0.25 * dust;
            // yellow shield on the wing, between wheel arch and door
            float2 sv = float2(q.z - 0.795, q.y - 0.70);
            float sh = max(abs(sv.x) - 0.026 + 0.35 * max(-sv.y, 0.0), abs(sv.y) - 0.036);
            if (a > 0.8 && sh < 0.0)
            {
                m.base = (sh > -0.003) ? float3(0.03, 0.03, 0.03) : float3(0.62, 0.42, 0.02);
                if (length(float2(sv.x * 1.5, sv.y)) < 0.013 + 0.005 * noise(sv * 260.0)) m.base = float3(0.01, 0.01, 0.01);
            }
            // nose badge
            float bd = rb2(float2(a, q.y - 0.445), float2(0.021, 0.029), 0.006);
            if (q.z > 2.1 && bd < 0.0)
            {
                m.base = (bd > -0.003) ? float3(0.35, 0.35, 0.35) : float3(0.62, 0.42, 0.02);
                float horse = length(float2(q.x * 1.6, q.y - 0.443)) - 0.012 + 0.006 * noise(q.xy * 260.0);
                if (horse < 0.0) m.base = float3(0.01, 0.01, 0.01);
            }
            // tail lamps
            float tl = length(float2(a - 0.64, q.y - 0.76));
            if (q.z < -2.0 && tl < 0.075)
            {
                m.base = float3(0.25, 0.005, 0.005);
                m.glow = float3(1.2, 0.03, 0.01) * step(0.045, tl);
            }
            // black lower edge
            if (q.y < 0.185)
            {
                m.base = lerp(float3(0.015, 0.015, 0.016), dustCol, dust * 0.3);
                m.rough = 0.5;
                m.coat = 0.0;
            }
        }
        else if (id < 11.5)
        {
            float film = fbm(q * 7.0, 3);
            // the cabin behind the glass: follow the view to the seats and the steering wheel
            float3 eye = toCar(CAM);
            float3 rd = normalize(q - eye);
            float3 inside = float3(0.006, 0.006, 0.007);
            if (rd.z < -0.05)
            {
                float3 h1 = q + rd * ((-0.32 - q.z) / rd.z);
                if (q.z > -0.32)
                {
                    float seat = rb2(float2(abs(h1.x) - 0.34, h1.y - 0.72), float2(0.23, 0.24), 0.10);
                    float headrest = rb2(float2(abs(h1.x) - 0.34, h1.y - 1.00), float2(0.12, 0.085), 0.05);
                    float shell = min(seat, headrest);
                    float3 hide = float3(0.13, 0.058, 0.026) * (0.55 + 0.45 * smoothstep(0.0, -0.06, shell));
                    inside = lerp(hide, inside, smoothstep(-0.004, 0.006, shell));
                }
                float3 h2 = q + rd * ((0.28 - q.z) / rd.z);
                if (q.z > 0.28)
                {
                    float wheelD = abs(length(h2.xy - float2(-0.34, 0.89)) - 0.165) - 0.014;
                    inside = lerp(float3(0.022, 0.022, 0.024), inside, smoothstep(-0.003, 0.004, wheelD));
                    if (h2.y < 0.90 + 0.05 * bell((h2.x + 0.34) / 0.2)) inside = float3(0.013, 0.013, 0.014);
                }
            }
            m = matte(inside + 0.002 * film, 0.025);
            m.coat = 1.0;
        }
        else if (id < 12.5)
        {
            m = matte(lerp(float3(0.022, 0.022, 0.023), dustCol, 0.10 + 0.25 * noise(q * 19.0) * dust), 0.8);
        }
        else if (id < 13.5)
        {
            m = matte(lerp(float3(0.20, 0.20, 0.215), dustCol, dust * 0.08), 0.30);
            m.metal = 0.8;
            m.coat = 0.5;
            float2 hubV = float2(q.z - ((q.z > -0.075) ? 1.25 : -1.40), q.y - 0.345);
            float hubR = length(hubV);
            if (hubR < 0.028 && a > 0.88)
            {
                m.base = (hubR < 0.011) ? float3(0.01, 0.01, 0.01) : float3(0.60, 0.40, 0.02);
                m.metal = 0.0;
            }
        }
        else if (id < 14.5)
        {
            float3 blk = float3(0.014, 0.014, 0.015);
            if (q.z > 2.0 && q.y > 0.17 && q.y < 0.41)
            {
                float2 e = abs(frac(float2(q.x + q.y, q.x - q.y) * 42.0) - 0.5);
                blk = lerp(float3(0.004, 0.004, 0.004), float3(0.035, 0.035, 0.037), step(0.36, max(e.x, e.y)));
            }
            m = matte(lerp(blk, dustCol, dust * 0.12), 0.55);
        }
        else if (id < 15.5)
        {
            float2 hl = lampShape(a, q.z);
            float axis = hl.x + lerp(0.055, 0.018, hl.y);
            m = matte(float3(0.03, 0.03, 0.033), 0.12);
            m.coat = 1.0;
            float lens1 = length(float2(a - 0.675, q.z - 1.985));
            float lens2 = length(float2(a - 0.705, q.z - 1.875));
            float ringD = min(abs(lens1 - 0.031), abs(lens2 - 0.027));
            if (ringD < 0.004) { m.base = float3(0.55, 0.55, 0.56); m.metal = 1.0; }
            if (min(lens1, lens2) < 0.024) m.base = float3(0.10, 0.11, 0.13);
            if (hl.y > 0.30 && axis < 0.006) m.glow = float3(2.4, 2.35, 2.2);
            if (min(lens1, lens2) < 0.015) m.glow = float3(3.0, 2.8, 2.4);
        }
        else if (id < 16.5)
        {
            float2 v = float2(q.z - ((q.z > -0.075) ? 1.25 : -1.40), q.y - 0.345);
            float rr = length(v);
            m = matte(float3(0.20, 0.195, 0.19) * (0.8 + 0.4 * noise(float2(rr * 400.0, 1.0))), 0.4);
            m.metal = 0.7;
        }
        else
        {
            m = matte(lerp(float3(0.58, 0.36, 0.015), dustCol, dust * 0.25), 0.4);
            m.coat = 0.6;
        }
    }
    return m;
}
