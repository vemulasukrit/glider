// Glider's one and only shader. Every pixel of the interface is drawn here:
// rounded shapes, soft shadows, text, hand-drawn ink, polygons and real glass
// that bends the live desktop behind it.
//
// Each shape is one "instance" (a quad). The pixel shader works out the exact
// distance to the shape's edge, so everything is sharp at any size.

cbuffer Frame : register(b0)
{
    float2 viewport;   // size of this layer, px
    float2 origin;     // where this layer's top-left sits inside the backdrop, px
    float2 backSize;   // backdrop texture size, px (0 = no backdrop available)
    float  time;       // seconds
    float  scale;      // screen px per layout unit
    uint4  first;      // x: number of the first shape in this run
};

struct Inst
{
    float4 rect;    // quad to cover, x y w h, px
    float4 shape;   // the shape itself, x y w h, px
    float4 radii;   // corner radii: top-left, top-right, bottom-right, bottom-left
    float4 fill0;   // colour, straight alpha
    float4 fill1;   // second colour (gradient end, border, outline)
    float4 params;  // x kind, y softness, z border width, w gradient angle
    float4 extra;   // depends on kind
    float4 clip;    // x0 y0 x1 y1, px
    uint2  pts;     // first point, number of points
    float  clipR;   // corner radius of the clip
    float  opacity;
};

StructuredBuffer<Inst>   insts    : register(t0);
StructuredBuffer<float4> points   : register(t1);
Texture2D<float>         glyphs   : register(t2);
Texture2D<float4>        pictures : register(t3);
Texture2D<float4>        backdrop : register(t4);
Texture2D<float4>        art      : register(t5);
SamplerState             smooth_  : register(s0);

struct V2P
{
    float4 pos : SV_Position;
    float2 p   : TEXCOORD0;
    nointerpolation uint id : TEXCOORD1;
};

V2P vs_main(uint v : SV_VertexID, uint id : SV_InstanceID)
{
    id += first.x;
    float2 corner = float2(v & 1, v >> 1);
    Inst i = insts[id];
    V2P o;
    o.p = i.rect.xy + corner * i.rect.zw;
    o.pos = float4(o.p.x / viewport.x * 2 - 1, 1 - o.p.y / viewport.y * 2, 0, 1);
    o.id = id;
    return o;
}

// ---------------------------------------------------------------- distances

float sdRound(float2 p, float4 rect, float4 radii)
{
    float2 h = rect.zw * 0.5;
    float2 q = p - (rect.xy + h);
    float r = q.x > 0 ? (q.y > 0 ? radii.z : radii.y) : (q.y > 0 ? radii.w : radii.x);
    r = min(r, min(h.x, h.y));
    float2 d = abs(q) - h + r;
    return min(max(d.x, d.y), 0) + length(max(d, 0)) - r;
}

float smin(float a, float b, float k)
{
    if (k < 0.01) return min(a, b);
    float h = saturate(0.5 + 0.5 * (b - a) / k);
    return lerp(b, a, h) - k * h * (1 - h);
}

float sdInk(float2 p, uint start, uint count)
{
    // xy position, z half width, w = 0 when the pen was lifted before this point
    float best = 1e6;
    float4 a = points[start];
    for (uint s = 1; s < count; s++)
    {
        float4 b = points[start + s];
        if (b.w > 0.5)
        {
            float2 pa = p - a.xy, ba = b.xy - a.xy;
            float h = saturate(dot(pa, ba) / max(dot(ba, ba), 1e-6));
            best = min(best, length(pa - ba * h) - lerp(a.z, b.z, h));
        }
        a = b;
    }
    if (count == 1) best = length(p - a.xy) - a.z;
    return best;
}

float sdPoly(float2 p, uint start, uint count)
{
    float d = 1e12;
    float s = 1;
    uint j = count - 1;
    for (uint i = 0; i < count; i++)
    {
        float2 vi = points[start + i].xy, vj = points[start + j].xy;
        float2 e = vj - vi, w = p - vi;
        float2 b = w - e * saturate(dot(w, e) / max(dot(e, e), 1e-6));
        d = min(d, dot(b, b));
        bool3 c = bool3(p.y >= vi.y, p.y < vj.y, e.x * w.y > e.y * w.x);
        if (all(c) || !any(c)) s = -s;
        j = i;
    }
    return s * sqrt(d);
}

float gauss_edge(float d, float sigma)
{
    // Smooth fall-off that looks like a blurred solid shape.
    float x = d / max(sigma * 1.41421356, 1e-3);
    float t = 1 / (1 + 0.47047 * abs(x));
    float erf_ = 1 - (0.3480242 * t - 0.0958798 * t * t + 0.7478556 * t * t * t) * exp(-x * x);
    return 0.5 - 0.5 * sign(x) * erf_;
}

float hash(float2 p)
{
    p = frac(p * float2(123.34, 345.45));
    p += dot(p, p + 34.345);
    return frac(p.x * p.y);
}

float4 over(float4 top, float4 below) { return top + below * (1 - top.a); }
float4 pre(float4 c) { return float4(c.rgb * c.a, c.a); }

// -------------------------------------------------------------------- glass
// One body of glass made of up to three parts that flow into each other:
//   the main bar (shape), a second panel, and a round bead.
// points[0] panel rect, [1] panel radii, [2] bead cx cy r wobble,
// points[3] flow panel, flow bead, wobble phase, bead lens strength
// points[4], [5] two colours that seep in from the edge (alpha = strength)
// points[6] the area whose brightness decides between light and dark glass

struct Body { float d; float bead; };

// A round drop whose outline ripples. `wobble` is how far, in px.
float sdDrop(float2 q, float r, float wobble, float phase)
{
    float a = atan2(q.y, q.x);
    float w = sin(a * 2 + phase * 0.7) * 0.46 + sin(a * 3 - phase) * 0.38 + sin(a * 4 + phase * 1.6) * 0.16;
    // A soft pebble between a circle and a square.
    float2 c = abs(q) / max(length(q), 1e-3);
    float bulge = pow(pow(c.x, 3.4) + pow(c.y, 3.4), -1 / 3.4);
    return length(q) - r * bulge - wobble * w;
}

// Corners that start turning early and never show where the straight line ends.
float sdSoft(float2 p, float4 rect, float r)
{
    float2 h = rect.zw * 0.5;
    r = min(r, min(h.x, h.y));
    float2 d = abs(p - rect.xy - h) - h + r;
    float2 m = max(d, 0);
    // A bar that is round all the way stays a true capsule.
    float n = r > min(h.x, h.y) - 0.51 ? 2.0 : 2.7;
    return min(max(d.x, d.y), 0) + pow(pow(m.x, n) + pow(m.y, n) + 1e-6, 1 / n) - r;
}

Body glassBody(float2 p, Inst i)
{
    float4 b = points[i.pts.x], br = points[i.pts.x + 1];
    float4 c = points[i.pts.x + 2], k = points[i.pts.x + 3];
    Body o;
    o.d = 1e5;
    o.bead = 0;
    if (i.shape.z > 0.5) o.d = sdSoft(p, i.shape, i.radii.x);
    if (b.z > 0.5) o.d = smin(o.d, sdSoft(p, b, br.x), k.x);
    if (c.z > 0.5)
    {
        float dc = sdDrop(p - c.xy, c.z, c.w, k.z);
        o.bead = saturate(0.5 + (o.d - dc) / max(c.z * 0.5, 1));
        o.d = smin(o.d, dc, k.y);
    }
    return o;
}

static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

float3 desk(float2 px, float lod)
{
    return backdrop.SampleLevel(smooth_, px / backSize, lod).rgb;
}

float3 deskSoft(float2 px, float r)
{
    // A light, even blur: just enough that words behind don't fight with ours.
    if (r < 0.35) return desk(px, 0);
    float lod = max(log2(r) - 0.6, 0);
    float3 c = desk(px, lod) * 0.20;
    [unroll] for (int s = 0; s < 8; s++)
    {
        float a = s * 0.78539816 + 0.39;
        c += desk(px + float2(cos(a), sin(a)) * r, lod) * 0.10;
    }
    return c;
}

// Clear glass inside our own window. It bends what was drawn under it at the rim,
// blurs nothing, and only darkens its middle so the words on it can be read.
float4 lens(float2 p, Inst i)
{
    // extra: x rim width px, y bend px, z how dark the middle is, w light on the rim
    float d = sdRound(p, i.shape, i.radii);
    float low = sdRound(p - float2(0, 7 * scale), i.shape, i.radii);
    float4 under = float4(0, 0, 0, 0.42 * gauss_edge(max(low, 0) + 2 * scale, 13 * scale));
    float cover = saturate(0.5 - d);
    if (cover <= 0) return under;

    float2 g = float2(sdRound(p + float2(1, 0), i.shape, i.radii) - sdRound(p - float2(1, 0), i.shape, i.radii),
                      sdRound(p + float2(0, 1), i.shape, i.radii) - sdRound(p - float2(0, 1), i.shape, i.radii));
    float2 n = g / max(length(g), 1e-4);
    float u = saturate(1 + d / max(i.extra.x, 1)); // 1 at the rim, 0 inside
    // Like the rounded edge of a thick plate: steep at the very rim.
    float bend = i.extra.y * (1 - sqrt(saturate(1 - u * u)));
    float3 col = 0;
    if (backSize.x > 1)
    {
        float2 most = backSize - 1;
        // Three looks close together, averaged: thin lines behind the rim stay calm and grey.
        [unroll] for (int k = -1; k <= 1; k++)
            col += backdrop.SampleLevel(smooth_, clamp(p - n * bend * (1 + 0.07 * k), 1, most) / backSize, 0).rgb / 3;
    }
    float clear = lerp(1 - i.extra.z, 1, u * u * 0.92);
    col = lerp(i.fill0.rgb, col * 1.12, clear);

    // Light runs along the rim: bright where it faces the lamp, softer opposite.
    float deep = max(-d, 0) / scale;
    float face = dot(n, normalize(float2(-0.45, -0.89)));
    float away = saturate(-face);
    float lamp = 0.13 + 0.50 * pow(saturate(face), 2.2) + 0.30 * away * away * away;
    col += i.extra.w * lamp * exp(-deep * deep * 1.1);
    col += i.extra.w * 0.075 * (0.35 + saturate(face) + 0.6 * away) * exp(-deep / 4.5);
    return over(under, float4(col, 1) * cover);
}

// Liquid glass has no colour of its own. Over something bright it is light with dark words, over something
// dark it is dark with light words. The whole body and every word on it look at the same few spots, so they
// always agree. 0 = light glass, 1 = dark glass.
float nightOf(float4 area)
{
    if (backSize.x <= 1) return 0;
    float lod = clamp(log2(max(area.w, 8)) - 0.5, 0, 7);
    float lum = 0;
    [unroll] for (int s = 0; s < 5; s++)
    {
        float2 at = origin + area.xy + area.zw * float2(0.1 + 0.2 * s, 0.5);
        lum += dot(desk(at, lod), LUMA) * 0.2;
    }
    return 1 - smoothstep(0.40, 0.46, lum);
}

// Words on glass carry a negative red instead of a colour: -1 is the ink, -2 its opposite. Green says which glass.
float4 inkOf(float4 c)
{
    if (c.r >= 0) return c;
    float night = c.g > 0.5 ? nightOf(points[(uint)(c.g - 0.5)]) : 0;
    float3 dark = float3(0.043, 0.055, 0.078), pale = float3(0.985, 0.98, 0.975);
    return float4(lerp(dark, pale, c.r < -1.5 ? 1 - night : night), c.a);
}

// A plain sheet: no rim, no shine. It is light on a light page and dark on a dark one, with a breath of the colours
// around it, and one fine line that sets it off.
float4 sheet(float d, float cover, Inst i, float4 under)
{
    float night = nightOf(points[i.pts.x + 6]);
    float3 col = lerp(float3(0.988, 0.986, 0.982), float3(0.104, 0.106, 0.114), night);
    if (backSize.x > 1)
    {
        float4 a = points[i.pts.x + 6];
        float3 around = desk(origin + a.xy + a.zw * 0.5, 6.5);
        float grey = dot(around, LUMA);
        col += (around - grey) * lerp(0.05, 0.09, night);
    }
    col = lerp(col, i.fill0.rgb, i.fill0.a);
    float is_dark = 1 - smoothstep(0.35, 0.65, dot(col, LUMA));
    float hair = saturate(1 - abs(d + 0.5 * max(scale, 1)) / max(scale, 1));
    col = lerp(col, is_dark.xxx, hair * lerp(0.13, 0.15, is_dark));
    return float4(saturate(col), 1) * cover + under * (1 - cover);
}

float4 glass(float2 p, Inst i)
{
    // extra: x rim width px, y bend px, z blur px of the middle, w shadow strength
    // fill0: a colour that somebody asked for (alpha = strength)
    Body b0 = glassBody(p, i);
    float d = b0.d;

    // Two shadows: a close one that holds it to the page, a wide one that lifts it off.
    float near_ = gauss_edge(max(glassBody(p - float2(0, 1.5 * scale), i).d, 0), 2.6 * scale);
    float far_ = gauss_edge(max(glassBody(p - float2(0, 7 * scale), i).d, 0) + 2 * scale, 11 * scale);
    float4 under = float4(0, 0, 0, saturate(i.extra.w * (0.55 * near_ + 1.15 * far_)));

    float cover = saturate(0.5 - d);
    if (cover <= 0) return under;
    if (i.extra.x <= 0) return sheet(d, cover, i, under);

    float e = 1.0;
    float2 g = float2(glassBody(p + float2(e, 0), i).d - glassBody(p - float2(e, 0), i).d,
                      glassBody(p + float2(0, e), i).d - glassBody(p - float2(0, e), i).d);
    float2 n = g / max(length(g), 1e-4);
    float steady = saturate(length(g) / (2 * e)); // 0 on the ridge where two sides meet

    // The rim is a quarter of a circle, like a drop lying on the page: flat in the middle, steep at the end.
    float band = max(i.extra.x, 1);
    float u = saturate(1 + d / band);
    float hill = 1 - sqrt(saturate(1 - u * u));
    float bend = hill * i.extra.y * steady;

    float night = nightOf(points[i.pts.x + 6]);
    float2 at = origin + p;
    float3 col;
    if (backSize.x > 1)
    {
        float blur = i.extra.z * (1 - smoothstep(0.10, 0.75, u));
        // The colours bend by slightly different amounts, so the rim has a breath of a rainbow.
        float2 r0 = at - n * bend * 0.90, r1 = at - n * bend, r2 = at - n * bend * 1.10;
        col = float3(deskSoft(r0, blur).r, deskSoft(r1, blur).g, deskSoft(r2, blur).b);

        // Clear, but calm: what lies behind keeps its colour and its shape and only loses contrast, and only as far
        // as the words need it. Nothing is laid over it, so it never looks like milk.
        float3 calm = desk(r1, 4.6 + log2(max(scale, 0.5)));
        float lum = dot(calm, LUMA);
        float3 light_ = lerp(calm, 1, saturate((0.78 - lum) / max(1 - lum, 0.02)) * 0.94 + 0.05);
        float3 dark_ = calm * min(1, 0.17 / max(lum, 0.02)) + 0.020;
        float3 ground = lerp(light_, dark_, night);
        float grey = dot(ground, LUMA);
        ground = lerp(grey.xxx, ground, 1.35);
        float3 quiet = ground + (col - calm) * lerp(0.24, 0.20, night);
        float clear = smoothstep(0.30, 0.95, u);
        col = lerp(quiet, col, clear * 0.86);
    }
    else
    {
        // Nobody can see the desktop, for example while it is being recorded.
        col = 0.955 - 0.05 * hill;
    }
    col = lerp(col, i.fill0.rgb, i.fill0.a * (1 - 0.45 * hill));

    // A question warms the glass from its edge.
    float4 ga = points[i.pts.x + 4], gb = points[i.pts.x + 5];
    float deep = max(-d, 0) / scale;
    float across = 0.5 + 0.5 * sin(p.x / scale * 0.0105 + p.y / scale * 0.017 + time * 0.35);
    float4 seep = lerp(ga, gb, across);
    col = lerp(col, seep.rgb, saturate(seep.a * (0.95 * exp(-pow(deep / 11.0, 1.25)) + 0.12)));

    // Light. The lamp wanders a little, so the rim is never quite still.
    float turn = -2.10 + 0.32 * sin(time * 0.45);
    float face = dot(n, float2(cos(turn), sin(turn)));
    float lit = saturate(face), back = saturate(-face);
    // A hair of light on the very edge: strong towards the lamp, and again opposite, where it leaves the glass.
    float hair = exp(-pow((deep - 0.55) / 0.62, 2));
    col += hair * (0.10 + 0.80 * pow(lit, 1.6) + 0.55 * pow(back, 2.6));
    // Its reflection inside the rim, softer and further in.
    col += exp(-pow((deep - band / scale * 0.34) / 2.1, 2)) * (0.05 + 0.20 * pow(lit, 2.4) + 0.10 * pow(back, 3)) * lerp(0.8, 1, night);
    // Where the rim turns away from the light it is darker. This is what shows glass on a white page.
    float shade = (pow(u, 2.6) * (0.13 + 0.15 * (1 - lit) * (1 - back)) + 0.16 * exp(-pow((deep - 1.7) / 1.0, 2))) * (1 - hair);
    col *= 1 - shade * lerp(1, 0.6, night);
    // A soft sheen that slides over the upper half.
    float top = saturate(1 - deep / 9.0) * lit * lit;
    col += top * lerp(0.05, 0.07, night);

    // Fine grain hides colour banding.
    col += (hash(floor(at) + frac(time) * 7.0) - 0.5) * 0.010;

    float4 body = float4(saturate(col), 1) * cover;
    return body + under * (1 - cover);
}

// -------------------------------------------------------------------- frost
// Blurred lights inside a dark body, the way coloured light looks behind frosted
// glass. `u` runs from -1 to 1. No line anywhere: everything melts.

float3 frost(float2 u, float t, float head, float loud, float3 shade, float3 body, float3 glow, float3 pale)
{
    float sn, cs;
    sincos(head, sn, cs);
    float2 v = float2(u.x * cs + u.y * sn, u.y * cs - u.x * sn);
    v += 0.13 * sin(v.yx * 2.3 + float2(t * 0.55, -t * 0.42)) + 0.06 * sin(v.yx * 4.1 + float2(-t * 0.8, t * 0.67));
    float3 col = lerp(shade, body, smoothstep(-0.70, 1.05, v.x));
    float wide = 0.25 + 0.27 * saturate(v.x * 0.5 + 0.5) + 0.34 * loud;
    float beam = exp(-pow(abs(v.y) / wide, 2.2)) * smoothstep(-0.92 - 0.4 * loud, -0.30, v.x);
    col = lerp(col, glow, beam * 0.94);
    float2 far_ = v - float2(1.02, -0.42);
    col = lerp(col, lerp(body, pale, 0.46), exp(-dot(far_, far_) / 0.42) * 0.62);
    return col;
}

float frostEdge(float depth) { return exp(-pow(max(depth, 0) / 0.215, 1.30)); }

// The orb: four soft petals. Closed they melt into a worn pebble;
// the more is going on, the further they open.
// points[0] wobble px, wobble phase, flow time, halo strength
// points[1] voice, speaking, awake 0..1, flash
// points[2] turn, how busy it is, how far the petals are open
// points[3..6] shade, body, glow, pale edge

static const int LOBES = 4;
static const float UNEVEN[LOBES] = { 0.000, 0.006, -0.004, 0.004 };

// Distance to the outline. `slope` is the soft direction away from the nearest
// lobe's middle, so the stone catches the light where it bulges.
float sdPetals(float2 q, float r, float wobble, float phase, float turn, float open, float melt, out float2 slope)
{
    float d = length(q) - r * lerp(0.62, 0.540, open);
    slope = q / max(r, 1) * 0.6;
    float sum = 0.6;
    [loop] for (int n = 0; n < LOBES; n++)
    {
        float a = turn + 0.785398 + n * 1.5707963;
        float sway = sin(phase + n * 2.4) * 0.65 + sin(phase * 0.6 - n * 1.3) * 0.35;
        float2 at = float2(cos(a), sin(a)) * (r * (lerp(0.462, 0.535, open) - UNEVEN[n]) + wobble * 0.55 * sway);
        float pr = r * (lerp(0.506, 0.463, open) + UNEVEN[n]) + wobble * 0.35 * sway;
        float2 v = q - at;
        float dp = length(v) - pr;
        d = smin(d, dp, r * melt);
        float w = exp(-max(dp + pr * 0.6, 0) / (r * 0.20));
        slope += v / pr * w;
        sum += w;
    }
    slope /= sum;
    return d;
}

// The light inside the petals: bright on top, melting into the deep colour below, always drifting.
float3 orbLight(float2 u, float t, float loud, float busy, float3 shade, float3 body, float3 glow, float3 pale)
{
    float2 v = u + 0.10 * sin(u.yx * 2.6 + float2(t * 0.60, -t * 0.47)) + 0.04 * sin(u.yx * 5.0 + float2(-t * 0.9, t * 0.7));
    float down = v.y * 0.88 + v.x * 0.20;
    float3 col = lerp(glow, body, smoothstep(-0.72, 0.10, down));
    float2 low = v - float2(0.10, 0.66);
    col = lerp(col, shade, 0.96 * exp(-dot(low, low) / 0.30));
    // A bright current that wanders through the middle; louder means wider.
    float2 m = v - float2(0.34 * sin(t * 0.52), -0.20 + 0.20 * cos(t * 0.41));
    col = lerp(col, lerp(glow, pale, 0.22), exp(-dot(m, m) / (0.07 + 0.22 * loud)) * (0.20 + 0.40 * loud + 0.20 * busy));
    return col;
}

// The edge of the petals, from outside in: a dark hairline, a bright one, a narrow band of
// pure colour, and then the light that runs around inside the glass like in a tube.
float3 orbEdge(float3 col, float2 u, float d, float r, float px, float up, float3 shade, float3 body, float3 glow, float3 pale)
{
    float deep = max(-d, 0.0) / r;
    float out_ = max(0.115 - deep, 0.0) / 0.046, in_ = max(deep - 0.115, 0.0) / 0.125;
    // It stays at the outside and does not run along the seams between the petals.
    float tube = exp(-out_ * out_) * exp(-pow(in_, 1.6)) * smoothstep(0.40, 0.80, length(u));
    float lit = lerp(0.60, 0.96, smoothstep(-0.9, 0.5, up));
    col = lerp(col, pale, tube * lit);
    float band = exp(-pow(deep / 0.055, 2.0));
    col = lerp(col, lerp(body, glow, 0.35), band * 0.80);
    float bright = saturate(1.0 - abs(d + 1.9 * px) / (0.9 * px));
    col = lerp(col, pale, bright * lerp(0.45, 0.85, saturate(0.5 + 0.5 * up)));
    float dark = saturate(1.0 - abs(d + 0.5 * px) / (0.9 * px));
    return lerp(col, shade * 0.62, dark * lerp(0.80, 0.42, saturate(0.5 + 0.5 * up)));
}

// The petals are clear clay glass. The desktop shines through them: turned round at the rim as in a thick lens,
// and coloured by the glass, so they are never empty and never quite the same on two pages.
// `h` runs from 0 at the outline to 1 where the glass is flat, `n` points outwards.
float3 orbClear(float3 col, float2 at, float2 u, float2 n, float h, float r, float t, float much, float3 shade, float3 body, float3 glow, float3 pale)
{
    if (backSize.x <= 1) return col;
    float away = 1 - h;
    float2 to = u * r * 0.22 + n * r * 1.10 * away * away;
    float blur = 0.9 * scale;
    float3 seen = float3(deskSoft(at - to * 0.88, blur).r, deskSoft(at - to, blur).g, deskSoft(at - to * 1.12, blur).b);
    float mean = dot(desk(at, 5.5), LUMA), lum = dot(seen, LUMA);
    // What is behind becomes light and dark clay, with a breath of its own colour.
    float tone = saturate(0.47 + (lum - mean) * 2.3 + (mean - 0.5) * 0.26);
    float3 clay = tone < 0.5 ? lerp(shade, body, tone * 2) : lerp(body, lerp(glow, pale, 0.35), tone * 2 - 1);
    clay = lerp(clay, clay * (0.45 + 0.75 * seen / max(max(seen.r, seen.g), max(seen.b, 0.12))), 0.46);
    return lerp(col, clay, much * lerp(0.86, 0.74, h));
}

// Light on the wet surface: a crisp streak towards the lamp, and light that gathers where it leaves the glass.
// `outer` is 0 in the seams between the petals, so all four stay one piece.
float3 orbShine(float3 col, float2 n, float h, float fine, float t, float outer, float3 glow, float3 pale)
{
    float turn = -2.12 + 0.30 * sin(t * 0.5);
    float face = dot(n, float2(cos(turn), sin(turn)));
    float gather = exp(-pow((h - 0.40) / 0.26, 2)) * pow(saturate(-face), 1.6);
    col += glow * gather * 0.34 * outer;
    float streak = exp(-pow((h - 0.46) / 0.075, 2)) * smoothstep(0.70, 0.98, face);
    col = lerp(col, float3(1, 1, 1), streak * 0.85 * outer);
    // On small petals the hair is never thinner than a pixel can show.
    float hair = exp(-pow((h - 0.030 - fine) / max(0.050, fine), 2));
    col = lerp(col, float3(1, 1, 1), hair * (0.10 + 0.75 * pow(saturate(face), 1.4) + 0.50 * pow(saturate(-face), 2.2)));
    return col;
}

// The arrow is a second piece of glass on top: dark in its middle, and at its rim it bends the light behind it.
// `a` is the distance to its outline, `n` points out of it, `thick` is half its width.
float3 orbArrow(float3 col, float2 u, float2 n, float a, float r, float thick, float px, float strong,
    float t, float loud, float busy, float3 shade, float3 body, float3 glow, float3 pale)
{
    float cover = saturate(0.5 - a / px);
    float in_ = saturate(max(-a, 0.0) / thick);
    float steep = pow(1.0 - in_, 3.0);
    float3 behind = orbLight(u - n * steep * 1.10, t, loud, busy, shade, body, glow, pale);
    float3 dark = saturate(behind * float3(0.52, 0.36, 0.33) - float3(0.09, 0.06, 0.05));
    float face = dot(n, normalize(float2(-0.45, -0.89)));
    // Clear at the rim, so the bent light shows there.
    float3 g = lerp(dark, behind, 0.85 * steep);
    // Light goes in at the top and gathers on the far side.
    g += glow * 0.45 * pow(1.0 - in_, 5.0) * saturate(-face);
    float2 w = (u - float2(-0.13, -0.17)) / float2(0.20, 0.085);
    g += pale * 0.10 * exp(-dot(w, w));
    float hair = saturate(1.0 - abs(a + 1.0 * px) / (0.95 * px));
    g = lerp(g, pale, hair * (0.16 + 0.76 * pow(saturate(face), 1.4) + 0.62 * pow(saturate(-face), 1.6)));
    // A small soft shadow on the glass below.
    float fall = exp(-pow(max(a, 0.0) / (r * 0.040), 1.3));
    col = lerp(col, col * lerp(shade, float3(1.0, 1.0, 1.0), 0.35), 0.30 * fall * strong);
    return lerp(col, g, cover * strong);
}

float signEdge(float2 p, Inst i) { return sdPoly(p, i.pts.x + 7, i.pts.y - 7) - i.radii.x; }

// extra: x how strong the arrow is, y half its width. radii.x how round its corners are.
float4 orb(float2 p, Inst i)
{
    float4 a0 = points[i.pts.x], a1 = points[i.pts.x + 1], a2 = points[i.pts.x + 2];
    float3 shade = points[i.pts.x + 3].rgb, body = points[i.pts.x + 4].rgb;
    float3 glow = points[i.pts.x + 5].rgb, pale = points[i.pts.x + 6].rgb;
    float r = max(i.shape.z * 0.5, 1);
    float2 q = p - (i.shape.xy + i.shape.zw * 0.5);
    float t = a0.z, awake = a1.z, open = a2.z;
    float2 slope, unused;
    float melt = lerp(0.42, 0.165, open);
    float d = sdPetals(q, r, a0.x, a0.y, a2.x, open, melt, slope);

    // A soft contact shadow, and light spilling out while the microphone is on.
    float below = sdPetals(q - float2(0, r * 0.07), r, a0.x, a0.y, a2.x, open, melt, unused);
    float4 o = float4(0, 0, 0, 0.26 * exp(-pow(max(below, 0) / (r * 0.12), 1.2)));
    float near = max(d, 0) / r;
    float halo = a0.w * awake * (0.55 * exp(-near * 5.0) + 0.45 * exp(-near * 2.1)) * saturate(1.50 - near);
    o = over(pre(float4(lerp(body, glow, 0.6), halo)), o);
    float cover = saturate(0.5 - d);
    if (cover <= 0) return o;

    float2 u = q / r;
    float loud = saturate(a1.x + a1.y * 0.7);
    float up = dot(slope, normalize(float2(-0.35, -0.94)));
    float3 col = orbLight(u, t, loud, a2.y, shade, body, glow, pale);
    float ring = sin(length(u) * 8.0 - t * 7.0) * smoothstep(0.15, 0.8, length(u));
    col = lerp(col, pale, saturate(ring) * a1.y * 0.18);
    float seeing = backSize.x > 1 ? awake : 0;
    float2 n = 0;
    float h = saturate(max(-d, 0) / (r * 0.36));
    float outer = smoothstep(0.52, 0.86, length(u));
    if (seeing > 0)
    {
        float2 e = float2(max(r * 0.05, 0.75), 0), no;
        float2 g = float2(sdPetals(q + e.xy, r, a0.x, a0.y, a2.x, open, melt, no) - sdPetals(q - e.xy, r, a0.x, a0.y, a2.x, open, melt, no),
                          sdPetals(q + e.yx, r, a0.x, a0.y, a2.x, open, melt, no) - sdPetals(q - e.yx, r, a0.x, a0.y, a2.x, open, melt, no));
        n = g / max(length(g), 1e-4);
        // Between the petals the glass is one smooth hill, not a crease.
        float2 round_ = q / max(length(q), 1e-3);
        n = normalize(lerp(round_, n, outer) + 1e-5);
        float hill = lerp(1, h, outer);
        col = orbClear(col, origin + p, u, n, hill, r, t, seeing, shade, body, glow, pale);
    }
    float3 solid = orbEdge(col, u, d, r, scale, up, shade, body, glow, pale);
    if (seeing > 0) solid = lerp(solid, orbShine(lerp(col, solid, 0.80), n, h, max(0.045, 0.85 * scale / (r * 0.36)), t, outer, glow, pale), seeing);
    col = solid;
    col = lerp(col, pale, a1.w * 0.45);

    float a = signEdge(p, i);
    if (a < r * 0.2)
    {
        float e = 0.8 * scale;
        float2 g = float2(signEdge(p + float2(e, 0), i) - signEdge(p - float2(e, 0), i), signEdge(p + float2(0, e), i) - signEdge(p - float2(0, e), i));
        col = orbArrow(col, u, g / max(length(g), 1e-4), a, r, max(i.extra.y, 1), scale, i.extra.x, t, loud, a2.y, shade, body, glow, pale);
    }
    col += (hash(floor(p) + frac(time) * 5.0) - 0.5) * 0.010;
    return pre(float4(saturate(col), 1)) * cover + o * (1 - cover);
}

// A solid piece of dark glass with round corners: the pointer.
// fill0 colour and how solid it is, fill1 the light caught inside,
// extra: x how strong the pale outline is, y shadow blur, z shadow strength, w shadow drop
float gemEdge(float2 p, Inst i) { return sdPoly(p, i.pts.x, i.pts.y) - i.radii.x; }

float4 gem(float2 p, Inst i)
{
    float d = gemEdge(p, i);
    float4 o = 0;
    if (i.extra.z > 0)
        o = float4(0, 0, 0, i.extra.z * gauss_edge(max(gemEdge(p - float2(0, i.extra.w), i), 0), max(i.extra.y, 0.5)));
    float wide = 1.15 * scale;
    o = over(pre(float4(1, 1, 1, i.extra.x)) * saturate(0.5 - (d - wide)), o);
    float cover = saturate(0.5 - d);
    if (cover <= 0) return o;

    float e = 0.8 * scale;
    float2 g = float2(gemEdge(p + float2(e, 0), i) - gemEdge(p - float2(e, 0), i), gemEdge(p + float2(0, e), i) - gemEdge(p - float2(0, e), i));
    float2 n = g / max(length(g), 1e-4);
    float thick = max(min(i.shape.z, i.shape.w) * 0.5, 1);
    float depth = saturate(max(-d, 0) / (thick * 0.62));
    float slope = pow(1 - depth, 1.6);               // steep at the rim, flat inside
    float2 L = normalize(float2(-0.45, -0.89));
    float face = dot(n, L);
    float2 u = (p - i.shape.xy - i.shape.zw * 0.5) / max(i.shape.zw * 0.5, 1);

    float3 col = i.fill0.rgb;
    float a = i.fill0.a;
    if (backSize.x > 1)
    {
        // The rim is clear glass: what is behind it bends into view.
        float3 seen = desk(origin + p - n * slope * thick * 0.9, 1.0);
        col = lerp(col, seen, 0.30 * slope * i.extra.x);
    }
    // Light goes in at the top and gathers on the far side.
    col = lerp(col, i.fill1.rgb, i.fill1.a * saturate(-face * 0.75 + 0.25) * pow(1 - depth, 1.15));
    col = lerp(col, i.fill1.rgb, i.fill1.a * 0.26 * smoothstep(-0.5, 1.0, dot(u, -L)));
    // One soft window of light, and a thin bright edge.
    float2 w = u - L * 0.36;
    float shine = lerp(0.12, 1, saturate(i.extra.x));   // the sign in the orb is flat
    col += 0.20 * exp(-dot(w, w) / 0.10) * a * shine;
    float line_ = saturate(1 - abs(d + 0.8 * scale) / (0.85 * scale));
    col += shine * line_ * (0.10 + 0.62 * pow(saturate(face), 1.6) + 0.22 * pow(saturate(-face), 2.5));
    return over(pre(float4(saturate(col), a)) * cover, o * (i.fill0.a > 0.98 ? 1 : 1 - cover));
}

// A frosted tile of any size: badges, buttons, whole cards.
// points[0] flow time, direction of the light, loudness; [1..4] the four colours
float4 tile(float2 p, Inst i)
{
    float4 a0 = points[i.pts.x];
    float d = sdSoft(p, i.shape, i.radii.x);
    float cover = saturate(0.5 - d);
    if (cover <= 0) return 0;
    float half_ = min(i.shape.z, i.shape.w) * 0.5;
    float2 u = (p - i.shape.xy - i.shape.zw * 0.5) / max(i.shape.zw * 0.5, 1);
    float3 pale = points[i.pts.x + 4].rgb;
    float3 col = frost(u, a0.x, a0.y, a0.z, points[i.pts.x + 1].rgb, points[i.pts.x + 2].rgb, points[i.pts.x + 3].rgb, pale);
    col = lerp(col, pale, 0.80 * frostEdge(max(-d, 0) / min(half_, 60 * scale)));
    col += (hash(floor(p)) - 0.5) * 0.012;
    return pre(float4(saturate(col), 1)) * cover;
}

// Clear soap-glass bubbles that lie over each other: the sign for thinking.
// Every bubble is sharp on the left and drifts out of focus to the right.
// points[n] centre x y, radius, strength. extra: x light where they overlap, y grey of the light
float4 bubbles(float2 p, Inst i)
{
    float rims = 0, lit = 0, both = 0;
    float2 mid = 0;
    float big = 1;
    for (uint k = 0; k < i.pts.y; k++) mid += points[i.pts.x + k].xy / max(i.pts.y, 1);
    for (uint n = 0; n < i.pts.y; n++)
    {
        float4 b = points[i.pts.x + n];
        float2 q = p - b.xy;
        float r = max(b.z, 1), l = length(q), d = l - r;
        float right = smoothstep(-0.15, 1.0, q.x / max(l, 1e-3));
        float soft = lerp(0.55 * scale + r * 0.006, r * 0.26, right * right);
        // The rim keeps its light when it blurs: wider means fainter.
        float rim = exp(-d * d / (2 * soft * soft)) * lerp(0.78, 0.30, right);
        float in_ = saturate(0.5 - d / max(soft * 1.6, 1));
        float up = saturate(0.55 - 0.45 * (q.y + q.x * 0.4) / r);
        rims += rim * b.w * lerp(0.62, 1.0, up);
        // The bubble in front is milky towards the light between them.
        float2 to = p - mid;
        float milk = n == 0 ? 0.42 * exp(-dot(to, to) / (r * r * 0.62)) : 0;
        lit += in_ * b.w * (0.045 + milk + 0.14 * pow(saturate(l / r), 5));
        both += in_ * b.w;
        big = max(big, r);
    }
    float2 m = p - mid - float2(big * 0.05, 0);
    float glow = exp(-dot(m, m) / (big * big * 0.55));
    float joint = smoothstep(0.95, 1.60, both) * i.extra.x * (0.20 + 0.75 * glow);
    float spill = exp(-dot(m, m) / (big * big * 1.35)) * 0.22 * i.extra.x;
    float a = 1 - exp(-(rims + lit + joint * 1.25 + spill));
    a += (hash(floor(p)) - 0.5) * 0.010 * a;
    return pre(float4(lerp(i.fill0.rgb, i.fill1.rgb, saturate(joint + rims * 0.4)), saturate(a) * i.fill0.a));
}

// Soft light that comes in over the left edge and reaches furthest at one height.
// extra: x height of the middle, y how far up and down, z how far in
float4 leak(float2 p, Inst i)
{
    float x = max(p.x - i.shape.x, 0), y = (p.y - i.extra.x) / max(i.extra.y, 1);
    float bell = exp(-y * y * 1.6);
    float reach = i.extra.z * (0.16 + 0.84 * bell * bell);
    float a = exp(-pow(x / max(reach, 1), 1.25) * 1.9) * (0.16 + 0.84 * exp(-y * y * 0.7));
    float4 c = lerp(i.fill0, i.fill1, smoothstep(-0.9, 0.9, y));
    a *= c.a;
    a += (hash(floor(p)) - 0.5) * 0.008 * saturate(a * 12);
    return pre(float4(c.rgb, saturate(a)));
}

// -------------------------------------------------------------------- pixel

float4 ps_main(V2P v) : SV_Target
{
    Inst i = insts[v.id];
    if (i.fill0.r < 0) i.fill0 = inkOf(i.fill0);
    if (i.fill1.r < 0) i.fill1 = inkOf(i.fill1);
    float2 p = v.p;
    float4 o = 0;
    uint kind = (uint)(i.params.x + 0.5);

    if (kind == 0) // filled rounded box, optional gradient and border
    {
        float d = sdRound(p, i.shape, i.radii);
        float soft = max(i.params.y, 1.0);
        float cover = saturate(0.5 - d / soft);
        float4 c = i.fill0;
        if (i.extra.x > 0.5)
        {
            float2 dir = float2(sin(i.params.w), cos(i.params.w));
            float2 q = (p - i.shape.xy - i.shape.zw * 0.5) / max(i.shape.zw, 1);
            c = lerp(i.fill0, i.fill1, saturate(dot(q, dir) + 0.5));
        }
        o = pre(c) * cover;
        if (i.params.z > 0)
        {
            float edge = saturate(0.5 - (abs(d + i.params.z * 0.5) - i.params.z * 0.5));
            o = over(pre(i.fill1) * edge, o);
        }
    }
    else if (kind == 1) // soft shadow or glow of a rounded box
    {
        float d = sdRound(p, i.shape, i.radii);
        o = pre(i.fill0) * gauss_edge(d, i.params.y);
        if (i.extra.x > 0.5) o *= saturate(d + 0.5); // outside only
    }
    else if (kind == 2) // text
    {
        float2 uv = i.extra.xy + (p - i.shape.xy);
        float a = glyphs.Load(int3(int2(floor(uv)), 0));
        a = pow(a, 0.86); // light words on dark need a touch more weight
        float4 c = i.fill0;
        if (i.params.z > 0) // a band of light travelling through the words
        {
            float x = (p.x - i.params.y) / i.params.z;
            c = lerp(i.fill0, i.fill1, exp(-x * x * 2.5));
        }
        o = pre(c) * a;
    }
    else if (kind == 3) // colour picture (emoji)
    {
        float2 uv = i.extra.xy + (p - i.shape.xy) / max(i.shape.zw, 1) * i.extra.zw;
        float w, h;
        pictures.GetDimensions(w, h);
        o = pictures.SampleLevel(smooth_, uv / float2(w, h), 0);
    }
    else if (kind == 4)
    {
        o = glass(p, i);
    }
    else if (kind == 5) // ink: any line, tapered, with outline and shadow
    {
        float d = sdInk(p, i.pts.x, i.pts.y);
        o = pre(i.fill0) * saturate(0.5 - d);
        if (i.params.z > 0) o = over(o, pre(i.fill1) * saturate(0.5 - (d - i.params.z)));
        if (i.params.y > 0) o = over(o, float4(0, 0, 0, i.extra.x) * gauss_edge(max(d, 0), i.params.y));
    }
    else if (kind == 6) // filled polygon with rounded corners
    {
        float d = sdPoly(p, i.pts.x, i.pts.y) - i.radii.x;
        float4 c = i.fill0;
        if (i.extra.x > 1.5)
        {
            // Three colours that melt into each other along a line.
            float4 ax = points[i.pts.x + i.pts.y];
            float2 l = ax.zw - ax.xy;
            float2 q = p - ax.xy;
            float g = dot(q, l) / max(dot(l, l), 1e-3) + 0.16 * (q.x * l.y - q.y * l.x) / max(dot(l, l), 1e-3);
            c = lerp(i.fill0, points[i.pts.x + i.pts.y + 1], smoothstep(0.10, 0.52, g));
            c = lerp(c, i.fill1, smoothstep(0.42, 0.88, g));
        }
        else if (i.extra.x > 0.5)
        {
            float2 dir = float2(sin(i.params.w), cos(i.params.w));
            float2 q = (p - i.shape.xy - i.shape.zw * 0.5) / max(i.shape.zw, 1);
            c = lerp(i.fill0, i.fill1, saturate(dot(q, dir) + 0.5));
        }
        o = pre(c) * saturate(0.5 - d);
        if (i.params.y > 0)
            o = over(o, float4(0, 0, 0, i.extra.y) * gauss_edge(max(d, 0), i.params.y));
        if (i.params.z > 0)
            o = over(o, pre(i.fill1) * saturate(0.5 - (d - i.params.z)));
    }
    else if (kind == 7) // spotlight: dims everything except one place
    {
        float d = sdRound(p, i.shape, i.radii);
        o = pre(i.fill0) * (1 - gauss_edge(d, max(i.params.y, 0.6)));
    }
    else if (kind == 8)
    {
        o = orb(p, i);
    }
    else if (kind == 9)
    {
        o = tile(p, i);
    }
    else if (kind == 11) // a drawing, colours already multiplied with their alpha
    {
        o = art.SampleLevel(smooth_, saturate((p - i.shape.xy) / max(i.shape.zw, 1)), 0);
    }
    else if (kind == 10)
    {
        o = gem(p, i);
    }
    else if (kind == 12)
    {
        o = bubbles(p, i);
    }
    else if (kind == 13)
    {
        o = leak(p, i);
    }
    else if (kind == 14)
    {
        o = lens(p, i);
    }

    float4 cr = float4(i.clip.xy, i.clip.zw - i.clip.xy);
    o *= saturate(0.5 - sdRound(p, cr, i.clipR.xxxx));
    return o * i.opacity;
}
