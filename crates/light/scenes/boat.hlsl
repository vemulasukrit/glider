#define CAM float3(-0.95,1.7,-4.95)
#define LOOK float3(0.0,0.84,0.3)
#define LENS 36.0
#define FSTOP 5.6
#define SUN float2(112.0,15.0)
#define CLOUDS 0.18
#define HAZE 0.00022
#define TOP 620.0
#define FAR 9000.0
#define EV 0.25

float3 boatLocal(float3 p){
    float2 q = p.xz - float2(0.55,0.15);
    float2 dir = float2(-0.77,-0.638);
    float3 l = float3(dot(q,dir), p.y - 0.025, dot(q,float2(0.638,-0.77)));
    l.y -= l.x*0.045;
    l.yz = turn(l.yz, 0.11);
    return l;
}

float shoreH(float2 x){
    float h = (0.45 - x.y)*0.085 + (noise(x*0.55)-0.5)*0.12 + (noise(x*0.13)-0.5)*0.35*smoothstep(1.0,5.0,abs(x.x)+abs(x.y));
    return min(h, 0.7) - max(x.y-3.0,0.0)*0.15;
}

float mountH(float2 x){
    float r = length((x - float2(-40.0,0.0))*float2(1.15,0.8));
    float rise = smoothstep(170.0,1200.0,r);
    if (rise <= 0.0) return -8.0;
    float n = ridges(x*0.0019 + float2(3.1,7.7),5);
    float valley = 0.35 + 0.65*smoothstep(0.03,0.45,abs(x.x/max(length(x),1.0) - 0.12));
    return -6.0 + rise*(40.0 + 300.0*n*n*valley + 22.0*fbm(x*0.012,3));
}

float2 stones(float3 p, float g, float size, float seed, float rmin, float rmax, float lift){
    float2 x = turn(p.xz, seed);
    x += (float2(noise(p.xz*3.1), noise(p.xz*3.1+19.0)) - 0.5)*size*0.45;
    float2 c = floor(x/size);
    float2 h = hash2(c + seed*13.0);
    float2 q = x - (c+0.5)*size - (h-0.5)*size*0.3;
    float r = size*lerp(rmin,rmax,hash(c+seed*5.0));
    float3 s = float3(q.x, p.y - g - r*lift, q.y);
    s.xz = turn(s.xz, h.x*6.28);
    s.xy = turn(s.xy, (h.y-0.5)*0.7);
    float d = ellipsoid(s, float3(r, r*(0.26+0.24*h.y), r*(0.55+0.4*h.x)));
    if (d < 0.04) d += (noise(p*(2.2/size) + seed) - 0.5)*size*0.13;
    float2 e = size*0.5 - abs(x - (c+0.5)*size);
    return float2(min(d, max(min(e.x,e.y),0.0) + size*0.12), hash(c + seed*29.0)*0.45);
}

float oar(float3 l, float3 a, float3 b){
    float d = capsule(l,a,b,0.022);
    float3 u = normalize(b-a);
    float3 q = l - b;
    float t = dot(q,u);
    float3 side = normalize(cross(u,float3(0,1,0)));
    float3 up = cross(side,u);
    float bl = box(float3(t-0.22, dot(q,up), dot(q,side)), float3(0.27,0.009,0.072),0.008);
    return min(d,bl);
}

float2 map(float3 p){
    float2 all = float2(p.y - 0.0015*noise(p.xz*float2(1.6,3.5)) - 0.0006*noise(p.xz*9.0), 1.0);
    float dist = length(p.xz);
    if (dist < 60.0) {
        float g = shoreH(p.xz);
        float gd = (p.y - g)*0.8;
        add(all, gd, 2.0);
        if (p.y - g < 0.2 && dist < 30.0) {
            float2 a = stones(p,g,0.16,0.4,0.2,0.56,0.22);
            add(all, a.x*0.75, 3.0+a.y);
            a = stones(p,g,0.085,2.1,0.2,0.55,0.25);
            add(all, a.x*0.75, 3.0+a.y);
            a = stones(p,g,0.47,1.3,0.06,0.36,0.15);
            add(all, a.x*0.75, 4.0+a.y);
        } else if (dist < 30.0) add(all, p.y - g - 0.15, 3.0);
        float rk = box(p - float3(-4.2,0.0,3.8), float3(1.6,1.0,1.2),0.3);
        if (rk < 0.5) {
            float3 q = p - float3(-4.2,0.0,3.8);
            float d = ellipsoid(q, float3(0.9,0.55,0.7));
            d = min(d, ellipsoid(q-float3(1.0,-0.05,-0.3), float3(0.4,0.26,0.35)));
            d += (fbm(p*2.3,3)-0.5)*0.28;
            add(all, d*0.7, 4.0);
        } else add(all, rk+0.2, 4.0);
        float3 pl = p - float3(0.1,0.0,0.8);
        float lg = capsule(pl, float3(1.0,0.2,-1.9), float3(2.9,0.16,-1.1), 0.35);
        if (lg < 0.3) {
            float d = limb(pl, float3(1.15,0.18,-1.85), float3(2.0,0.19,-1.45), 0.09,0.068);
            d = min(d, limb(pl, float3(2.0,0.19,-1.45), float3(2.9,0.14,-1.3), 0.068,0.035));
            d = min(d, limb(pl, float3(1.9,0.2,-1.5), float3(2.2,0.48,-1.62), 0.03,0.008));
            d += (noise(p*28.0)-0.5)*0.012 + (noise(p*7.0)-0.5)*0.03;
            add(all, d*0.7, 7.0);
        } else add(all, lg, 7.0);
        for (int i = 0; i < 2; i++) {
            float3 o = i == 0 ? float3(-2.8,0.0,1.6) : float3(3.5,0.0,2.0);
            float3 q = p - o;
            float gb = box(q - float3(0.0,0.45,0.0), float3(1.0,0.65,0.75),0.0);
            if (gb < 0.15) {
                float2 c = floor(q.xz/0.075);
                float2 h = hash2(c + i*7.0);
                float2 mid = (c+0.5)*0.075;
                float clump = saturate(1.35 - length(mid/float2(0.75,0.55)))*smoothstep(0.3,0.65,noise(mid*4.5 + i*9.0));
                float ht = (0.2 + 0.95*h.y*h.y + 0.2*h.x)*clump;
                float2 v = q.xz - mid - (h-0.5)*0.03;
                v -= (h.yx-0.5)*(q.y*0.12 + q.y*q.y*0.25) + float2(0.035,0.01)*q.y*q.y;
                float blade = max(length(v) - 0.0035*saturate(1.0 - q.y/max(ht,0.01)) - 0.0008, max(q.y - ht, -q.y-0.1));
                if (ht < 0.08 || hash(c+17.0) < 0.3) blade = 0.1;
                float2 e = 0.0375 - abs(q.xz - mid);
                add(all, min(blade*0.55, max(min(e.x,e.y),0.0)+0.008), 12.0);
            } else add(all, gb+0.03, 12.0);
        }
    }
    float3 l = boatLocal(p);
    float bb = box(l - float3(0.0,0.4,0.0), float3(2.15,0.55,1.0),0.0);
    if (bb < 0.2) {
        float t = l.x/1.9;
        float tf = max(t,0.0);
        float w = t > 0.0 ? 0.69*(1.0 - pow(saturate(tf),2.3)) : 0.69*(1.0 - 0.32*t*t);
        float s = 0.45 + 0.09*t*t + 0.09*tf*tf*tf;
        float k = 0.2*pow(saturate(t),5.0) + 0.04*pow(saturate(-t),3.0);
        float u = saturate((l.y-k)/(s-k));
        float W = w*pow(u,0.42);
        float lap = 0.024*(1.0 - frac(u*5.0));
        float az = abs(l.z);
        float ends = abs(l.x) - 1.9;
        float outer = max(max(az - W - lap, k - l.y), max(l.y - s, ends));
        float inner = max(max(az - W + 0.028, k + 0.05 - l.y), -l.x - 1.855);
        add(all, max(outer, -inner)*0.6, 5.0);
        float rx = abs(frac(l.x/0.34)-0.5)*0.34;
        float rib = max(max(rx - 0.018, inner), -(max(az - W + 0.05, k + 0.072 - l.y)));
        rib = max(rib, max(l.y - s + 0.02, abs(l.x)-1.7));
        add(all, rib*0.6, 6.0);
        float gw = max(box2(float2(az - w - 0.004, l.y - s), float2(0.03,0.022), 0.009), ends);
        add(all, gw*0.7, 6.0);
        float tr = max(box2(float2(l.x + 1.885, l.y - s), float2(0.025,0.022),0.008), az - w);
        add(all, tr*0.7, 6.0);
        add(all, limb(l, float3(1.7,0.09,0.0), float3(1.93,0.65,0.0), 0.028,0.033), 6.0);
        add(all, capsule(l, float3(-1.88,0.03,0.0), float3(1.6,0.0,0.0), 0.025), 6.0);
        float seat = min(box(l - float3(-1.55,0.38,0.0), float3(0.3,0.022,0.7),0.008),
                     min(box(l - float3(-0.35,0.39,0.0), float3(0.14,0.022,0.8),0.008),
                         box(l - float3(0.8,0.41,0.0), float3(0.13,0.022,0.8),0.008)));
        add(all, max(seat, az - W + 0.02)*0.7, 8.0);
        add(all, oar(l, float3(-1.25,0.36,-0.05), float3(0.35,0.62,0.82)), 8.0);
        add(all, oar(l, float3(-1.3,0.37,-0.12), float3(0.85,0.39,-0.3)), 8.0);
        float3 ol = float3(l.x+0.15, l.y - s - 0.035, az - w);
        add(all, max(torus(ol.xzy.xzy, 0.03,0.008), -ol.y-0.02), 9.0);
    } else add(all, bb+0.05, 5.0);
    float rb = box(p - float3(-1.8,0.3,-1.3), float3(1.0,0.6,0.7),0.0);
    if (rb < 0.2) {
        float3 a = float3(-0.89,0.66,-1.07);
        float d = capsule(p, a, float3(-1.12,0.27,-1.12), 0.012);
        d = min(d, capsule(p, float3(-1.12,0.27,-1.12), float3(-1.4,0.14,-1.08), 0.012));
        d = min(d, capsule(p, float3(-1.4,0.14,-1.08), float3(-1.75,0.14,-0.85), 0.012));
        d = min(d, torus(p - float3(-1.88,0.14,-0.82), 0.13,0.014));
        d = min(d, torus(p - float3(-1.86,0.165,-0.8), 0.1,0.014));
        add(all, d, 9.0);
    } else add(all, rb+0.05, 9.0);
    if (dist > 100.0) {
        float h = mountH(p.xz);
        add(all, (p.y - h)*0.45, 10.0);
        if (p.y - h < 30.0 && h < 120.0) {
            float2 c = floor(p.xz/8.0);
            float2 rn = hash2(c);
            float2 q = p.xz - (c+0.5)*8.0 - (rn-0.5)*3.5;
            float th = (5.0 + 20.0*hash(c+7.0)*hash(c+23.0) + 5.0*hash(c+11.0))*(0.6+0.8*noise(c*0.23));
            float ch = mountH((c+0.5)*8.0 + (rn-0.5)*3.5);
            float d = 3.0;
            if (ch > 0.8 && fbm(c*0.13,3) > 0.43) {
                float y = p.y - ch;
                float r = (1.0 - saturate(y/th))*th*0.17*(0.7+0.5*frac(y*0.55));
                d = max(length(q)-r, max(-y, y-th))*0.6;
            }
            float2 e = 4.0 - abs(p.xz - (c+0.5)*8.0);
            add(all, min(d, max(min(e.x,e.y),0.0)+0.8), 11.0);
        } else if (h < 120.0) add(all, p.y - h - 26.0, 10.0);
    } else add(all, 101.0 - dist, 10.0);
    return all;
}

Mat mat(float id, float3 p, float3 n){
    Mat m = matte(float3(0.2,0.2,0.2), 0.8);
    float wet = 1.0 - smoothstep(0.015,0.09, p.y + (noise(p.xz*4.0)-0.5)*0.04);
    if (id < 1.5) {
        m = matte(float3(0.008,0.016,0.017), 0.015);
        float sh = smoothstep(-0.12,0.0,shoreH(p.xz));
        if (length(p.xz) < 30.0) m.base = lerp(m.base, float3(0.06,0.055,0.035)*(0.4+cells(p.xz*9.0).y), sh);
        m.coat = 1.0;
        float far = smoothstep(90.0,330.0,length(p.xz))*smoothstep(0.3,0.75,fbm(p.xz*float2(0.008,0.035),4));
        m.glow = float3(0.09,0.115,0.15)*far;
        m.rough = 0.012 + 0.09*smoothstep(0.5,0.75,fbm(p.xz*float2(0.05,0.3),3));
    } else if (id < 4.5) {
        float h = saturate(frac(id)/0.45), h2 = frac(h*7.31);
        float3 col = lerp(float3(0.16,0.15,0.14), float3(0.4,0.37,0.32), h);
        if (h2 > 0.82) col = float3(0.22,0.17,0.13);
        if (h2 < 0.14) col = float3(0.09,0.095,0.1);
        col *= 0.65 + 0.5*fbm(p*17.0,3) + 0.25*noise(p*140.0);
        col = lerp(col, float3(0.38,0.37,0.33), smoothstep(0.08,0.0,abs(noise(p*11.0)-0.5))*step(0.7,h2)*0.7);
        if (id < 2.5) col = float3(0.11,0.095,0.075)*(0.5+fbm(p.xz*30.0,3));
        m = matte(col*lerp(1.0,0.45,wet), lerp(0.85,0.18,wet));
        m.coat = wet*0.6;
    } else if (id < 6.5 || (id > 7.5 && id < 8.5)) {
        float3 l = boatLocal(p);
        float grain = fbm(float3(l.x*2.5, l.y*60.0, l.z*60.0),3);
        float3 wood = lerp(float3(0.09,0.065,0.045), float3(0.27,0.22,0.17), grain);
        wood = lerp(wood, float3(0.22,0.21,0.19), smoothstep(0.4,0.7,fbm(l*3.0,3))*0.6);
        m = matte(wood, 0.72);
        float t = l.x/1.9;
        float s = 0.45 + 0.09*t*t + 0.09*pow(max(t,0.0),3.0);
        float wear = fbm(l*float3(5.0,26.0,14.0),4) + (fbm(l*2.3,3)-0.5)*0.45 + (noise(l*70.0)-0.5)*0.12;
        float outside = step(0.0, n.y*-1.0 + 0.55);
        if (id < 5.5) {
            float k = 0.2*pow(saturate(t),5.0);
            float u = saturate((l.y-k)/(s-k));
            float3 paint = u > 0.79 ? float3(0.45,0.43,0.37) : float3(0.055,0.14,0.16);
            float w = t > 0.0 ? 0.69*(1.0 - pow(saturate(t),2.3)) : 0.69*(1.0 - 0.32*t*t);
            bool ext = abs(l.z) > w*pow(u,0.42) - 0.012 || l.x < -1.875;
            if (ext && wear < 0.57) { m.base = paint*(0.7+0.5*fbm(l*9.0,3)); m.rough = 0.45; }
            if (!ext && wear < 0.4) m.base = float3(0.25,0.24,0.2);
            float seam = smoothstep(0.08,0.0,frac(u*5.0));
            m.base *= 1.0 - 0.6*seam;
            if (ext) m.base = lerp(m.base, float3(0.045,0.05,0.025), smoothstep(0.2,0.07,l.y + 0.1*noise(l*11.0)));
            float2 nail = float2(frac(l.x/0.17)-0.5, frac(u*5.0)-0.18);
            if (ext && length(nail*float2(0.17,0.1)) < 0.007) m.base = float3(0.09,0.045,0.025);
        } else {
            m.base *= 1.15;
            if (id < 6.5 && wear < 0.38) m.base = float3(0.16,0.07,0.04);
        }
        m.base *= 0.8 + 0.4*noise(l*25.0);
    } else if (id < 7.5) {
        float bark = fbm(p*float3(5.0,55.0,55.0),3);
        m = matte(float3(0.3,0.26,0.21)*(0.3+1.2*bark)*(1.0 - 0.7*smoothstep(0.07,0.0,abs(noise(p*float3(3.0,35.0,35.0))-0.5))), 0.85);
    } else if (id > 11.5) {
        m = matte(lerp(float3(0.14,0.15,0.04), float3(0.45,0.33,0.14), smoothstep(0.25,0.7,noise(p.xz*13.0))), 0.6);
        m.thin = 0.5;
    } else if (id < 9.5) {
        m = matte(float3(0.22,0.17,0.1)*(0.7+0.5*noise(p*180.0)), 0.9);
    } else {
        if (id < 10.5) {
            float rock = smoothstep(0.82,0.62,n.y + (fbm(p.xz*0.03,3)-0.5)*0.4);
            rock = max(rock, smoothstep(150.0,250.0,p.y));
            float3 green = lerp(float3(0.025,0.045,0.02), float3(0.1,0.09,0.04), fbm(p.xz*0.05,3));
            float3 grey = float3(0.2,0.19,0.18)*(0.6+0.8*fbm(p*float3(0.06,0.2,0.06),3));
            m = matte(lerp(green,grey,rock), 0.9);
            float snow = smoothstep(230.0,300.0,p.y + 80.0*fbm(p.xz*0.025,4))*smoothstep(0.45,0.75,n.y);
            m.base = lerp(m.base, float3(0.75,0.77,0.8), snow);
        } else m = matte(float3(0.018,0.035,0.022)*(0.6+fbm(p*0.4,3)), 0.9);
        float top = 4.0 + 30.0*smoothstep(0.35,0.75,fbm(p.xz*0.007,4));
        float mist = exp(-max(p.y,0.0)/(top*0.6))*smoothstep(130.0,380.0,length(p.xz))*0.6;
        m.base *= 1.0 - mist;
        m.glow = float3(0.09,0.115,0.15)*mist;
    }
    return m;
}
